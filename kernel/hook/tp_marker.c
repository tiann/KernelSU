#include "hook/tp_marker.h"

#include <linux/cred.h>
#include <linux/spinlock.h>
#include <linux/version.h>
#include <linux/sched/signal.h>

#include "policy/allowlist.h"
#include "selinux/selinux.h"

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
        ksu_mark_task(t, mark);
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
        if (t->pid != 1 && !t->mm) {
            // skip kernel threads, but always allow pid 1
            continue;
        }
        const struct cred *cred = get_task_cred(t);
        int uid = cred->uid.val;
        bool ksu_root_process = uid == 0 && is_task_ksu_domain(cred);
        bool is_zygote_process = is_zygote(cred);
        bool is_shell = uid == 2000;
        // before boot completed, we shall mark init for marking zygote
        bool is_init = t->pid == 1;
        ksu_mark_task(t, ksu_root_process || is_zygote_process || is_shell || is_init || ksu_is_allow_uid(uid));
        put_cred(cred);
    }
    read_unlock(&tasklist_lock);
    ksu_tp_marker_unlock(&flags);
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
