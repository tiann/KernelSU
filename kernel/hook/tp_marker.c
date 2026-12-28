#include "hook/tp_marker.h"

#include <linux/cred.h>
#include <linux/spinlock.h>
#include <linux/version.h>
#include <linux/sched/signal.h>

#include "infra/pidns.h"
#include "klog.h" // IWYU pragma: keep
#include "policy/allowlist.h"
#include "selinux/selinux.h"

#ifdef CONFIG_TRACEPOINTS
#include <trace/events/sched.h>
#endif

static DEFINE_SPINLOCK(tracepoint_reg_lock);
static bool ksu_only_listener;

void ksu_tp_marker_lock(unsigned long *flags)
{
    spin_lock_irqsave(&tracepoint_reg_lock, *flags);
}

void ksu_tp_marker_unlock(unsigned long *flags)
{
    spin_unlock_irqrestore(&tracepoint_reg_lock, *flags);
}

static void set_syscall_tracepoint(struct task_struct *t, bool enable)
{
#if LINUX_VERSION_CODE >= KERNEL_VERSION(5, 11, 0)
    if (enable)
        set_task_syscall_work(t, SYSCALL_TRACEPOINT);
    else
        clear_task_syscall_work(t, SYSCALL_TRACEPOINT);
#else
    if (enable)
        set_tsk_thread_flag(t, TIF_SYSCALL_TRACEPOINT);
    else
        clear_tsk_thread_flag(t, TIF_SYSCALL_TRACEPOINT);
#endif
}

void ksu_set_only_listener_locked(bool only_listener)
{
    struct task_struct *p, *t;

    if (ksu_only_listener == only_listener)
        return;

    // Preserve manual marks when another listener joins or leaves
    WRITE_ONCE(ksu_only_listener, only_listener);
    read_lock(&tasklist_lock);
    for_each_process_thread (p, t) {
        set_syscall_tracepoint(t, !only_listener || ksu_task_marked(t));
    }
    read_unlock(&tasklist_lock);
}

void ksu_mark_task(struct task_struct *t, bool mark)
{
    if (mark)
        set_tsk_thread_flag(t, TIF_KSU_SYSCALL_TRACEPOINT_REDIRECT);
    else
        clear_tsk_thread_flag(t, TIF_KSU_SYSCALL_TRACEPOINT_REDIRECT);

    if (READ_ONCE(ksu_only_listener))
        set_syscall_tracepoint(t, mark);
}

void ksu_unmark_current(void)
{
    unsigned long flags;

    // Do not clear the shared flag while another listener joins
    ksu_tp_marker_lock(&flags);
    ksu_mark_task(current, false);
    ksu_tp_marker_unlock(&flags);
}

// Process marking management
static void handle_process_mark(bool mark)
{
    struct task_struct *p, *t;

    read_lock(&tasklist_lock);
    for_each_process_thread (p, t) {
        // Never mark a container host, its tasks are not Android
        ksu_mark_task(t, mark && ksu_task_in_android_pidns(t));
    }
    read_unlock(&tasklist_lock);
}

void ksu_mark_all_process(void)
{
    handle_process_mark(true);
}

void ksu_unmark_all_process(void)
{
    handle_process_mark(false);
}

void ksu_mark_running_process(void)
{
    struct task_struct *p, *t;
    unsigned long flags;

    ksu_tp_marker_lock(&flags);
    read_lock(&tasklist_lock);
    for_each_process_thread (p, t) {
        // before boot completed, we shall mark init for marking zygote
        bool is_init = ksu_pidns_may_be_android_init(t);
        if (!is_init && !t->mm) {
            // skip kernel threads, but always allow init
            continue;
        }
        if (!ksu_task_may_be_in_android_pidns(t)) {
            // a container host, which may have inherited a mark from its init
            ksu_mark_task(t, false);
            continue;
        }
        const struct cred *cred = get_task_cred(t);
        int uid = cred->uid.val;
        bool ksu_root_process = uid == 0 && is_task_ksu_domain(cred);
        bool is_zygote_process = is_zygote(cred);
        bool is_shell = uid == 2000;
        ksu_mark_task(t, ksu_root_process || is_zygote_process || is_shell || is_init || ksu_is_allow_uid(uid));
        put_cred(cred);
    }
    read_unlock(&tasklist_lock);
    ksu_tp_marker_unlock(&flags);
}

#ifdef CONFIG_TRACEPOINTS
/*
 * Until Android's pid namespace is decided, mark every task that starts as pid
 * 1 of a new namespace. A container host may spawn Android's init from a
 * process that was never marked, and the init must be marked from its first
 * syscall on for its selinux_setup exec to be seen. The child has not run yet
 * when sched_process_fork fires.
 */
static void ksu_pidns_fork_probe(void *data, struct task_struct *parent, struct task_struct *child)
{
    unsigned long flags;

    if (ksu_pidns_decided() || !ksu_pidns_may_be_android_init(child))
        return;

    ksu_tp_marker_lock(&flags);
    // Recheck under the lock the decided sweep takes: unregistering this probe
    // does not wait for running callbacks, and once Android's namespace is
    // decided only its init may still be marked
    if (ksu_pidns_may_be_android_init(child))
        ksu_mark_task(child, true);
    ksu_tp_marker_unlock(&flags);
}

static int ksu_pidns_fork_probe_registered;

void __init ksu_mark_pidns_inits_start(void)
{
    int ret;

    if (ksu_pidns_decided())
        return;

    ret = register_trace_sched_process_fork(ksu_pidns_fork_probe, NULL);
    if (ret) {
        pr_warn("tp_marker: cannot watch new pid namespaces: %d\n", ret);
        return;
    }
    WRITE_ONCE(ksu_pidns_fork_probe_registered, 1);
}

// The caller syncs tracepoints before the probe's text can go away
void ksu_mark_pidns_inits_stop(void)
{
    if (xchg(&ksu_pidns_fork_probe_registered, 0))
        unregister_trace_sched_process_fork(ksu_pidns_fork_probe, NULL);
}
#else
void __init ksu_mark_pidns_inits_start(void)
{
}

void ksu_mark_pidns_inits_stop(void)
{
}
#endif

static void ksu_unmark_non_android_process(void)
{
    struct task_struct *p, *t;
    unsigned long flags;

    ksu_tp_marker_lock(&flags);
    read_lock(&tasklist_lock);
    for_each_process_thread (p, t) {
        if (ksu_task_marked(t) && !ksu_task_in_android_pidns(t))
            ksu_mark_task(t, false);
    }
    read_unlock(&tasklist_lock);
    ksu_tp_marker_unlock(&flags);
}

void ksu_mark_handle_pidns_decided(void)
{
    ksu_mark_pidns_inits_stop();

    // Tasks outside a child namespace are the host: drop the marks they
    // inherited while it was undecided
    if (ksu_android_in_child_pidns())
        ksu_unmark_non_android_process();
}

// Get task mark status
// Returns: 1 if marked, 0 if not marked, -ESRCH if task not found
int ksu_get_task_mark(pid_t pid)
{
    struct task_struct *task;
    int marked = -ESRCH;

    rcu_read_lock();
    task = find_task_by_vpid(pid);
    if (task)
        marked = ksu_task_marked(task);
    rcu_read_unlock();

    return marked;
}

// Set task mark status
// Returns: 0 on success, -ESRCH if task not found
int ksu_set_task_mark(pid_t pid, bool mark)
{
    struct task_struct *task;
    int ret = -ESRCH;

    rcu_read_lock();
    task = find_task_by_vpid(pid);
    if (task) {
        ksu_mark_task(task, mark);
        ret = 0;
    }
    rcu_read_unlock();

    return ret;
}
