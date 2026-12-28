#include <linux/cred.h>
#include <linux/kernel.h>
#include <linux/moduleparam.h>
#include <linux/pid.h>
#include <linux/pid_namespace.h>
#include <linux/proc_ns.h>
#include <linux/rcupdate.h>
#include <linux/sched.h>
#include <linux/sched/task.h>
#include <linux/spinlock.h>
#include <linux/string.h>
#include <linux/user_namespace.h>

#include "klog.h" // IWYU pragma: keep
#include "infra/pidns.h"
#include "selinux/selinux.h"

enum ksu_pidns_mode {
    // Android's namespace is the one its init runs in, see ksu_pidns_init()
    KSU_PIDNS_AUTO,
    // Android runs in the initial namespace, exactly as on a phone
    KSU_PIDNS_INIT,
    // Android runs in a child namespace, nothing in the initial one is Android
    KSU_PIDNS_CHILD,
};

static const char *const ksu_pidns_mode_names[] = {
    [KSU_PIDNS_AUTO] = "auto",
    [KSU_PIDNS_INIT] = "init",
    [KSU_PIDNS_CHILD] = "child",
};

static int ksu_pidns_mode = KSU_PIDNS_AUTO;

static int ksu_pidns_mode_set(const char *val, const struct kernel_param *kp)
{
    int mode = sysfs_match_string(ksu_pidns_mode_names, val);

    if (mode < 0)
        return mode;
    *(int *)kp->arg = mode;
    return 0;
}

// Load time only: the parameter has no sysfs entry, so no getter is needed
static const struct kernel_param_ops ksu_pidns_mode_ops = {
    .set = ksu_pidns_mode_set,
};
module_param_cb(pidns, &ksu_pidns_mode_ops, &ksu_pidns_mode, 0);

struct pid_namespace *ksu_android_pidns_ptr __read_mostly = &init_pid_ns;
bool ksu_pidns_child_only __read_mostly;

static DEFINE_SPINLOCK(ksu_pidns_lock);
static bool ksu_pidns_bound;

// Pin the caller's pid namespace through the kernel's pid namespace operations,
// i.e. its own get_pid_ns()/put_pid_ns(). Built without CONFIG_PID_NS (GKI
// headers) those are empty inlines, and the reference count itself changed form
// across kernel versions. The operations exist exactly when the running kernel
// has child pid namespaces.
static struct pid_namespace *ksu_pin_current_pidns(void)
{
    const struct proc_ns_operations *ops = READ_ONCE(init_pid_ns.ns.ops);
    struct ns_common *ns = ops ? ops->get(current) : NULL;

    return ns ? container_of(ns, struct pid_namespace, ns) : NULL;
}

static void ksu_unpin_pidns(struct pid_namespace *ns)
{
    init_pid_ns.ns.ops->put(&ns->ns);
}

// Only a pid namespace owned by the initial user namespace can be Android's.
// Creating one takes CAP_SYS_ADMIN there, which a container host has; an
// unprivileged user needs a user namespace of its own first, so its pid
// namespaces can neither be marked as candidates nor be bound.
static bool ksu_pidns_owned_by_host(struct pid_namespace *ns)
{
    return ns == &init_pid_ns || ns->user_ns == &init_user_ns;
}

// Decide Android's namespace once: the initial one or the caller's own pid
// namespace. Returns true if this call decided it.
static bool ksu_pidns_bind(struct pid_namespace *ns, const char *why)
{
    struct pid_namespace *pinned = NULL;
    bool decided = false;

    if (!ksu_pidns_owned_by_host(ns)) {
        pr_warn("pidns: ignoring a pid namespace owned by a user namespace (%s)\n", why);
        return false;
    }

    if (ns != &init_pid_ns) {
        pinned = ksu_pin_current_pidns();
        if (pinned != ns) {
            if (pinned)
                ksu_unpin_pidns(pinned);
            return false;
        }
    }

    spin_lock(&ksu_pidns_lock);
    if (!ksu_pidns_bound) {
        // Published before the flag: whoever sees the flag sees the namespace
        if (pinned) {
            smp_store_release(&ksu_android_pidns_ptr, pinned);
            pinned = NULL;
        }
        smp_store_release(&ksu_pidns_bound, true);
        decided = true;
    }
    spin_unlock(&ksu_pidns_lock);

    if (pinned)
        ksu_unpin_pidns(pinned);
    if (!decided)
        return false;

    if (ns == &init_pid_ns)
        pr_info("pidns: Android runs in the initial pid namespace (%s)\n", why);
    else
        pr_info("pidns: Android runs in a child pid namespace, level %u (%s)\n", ns->level, why);
    return true;
}

bool ksu_pidns_decided(void)
{
    return smp_load_acquire(&ksu_pidns_bound);
}

// pid 1 of a child namespace, i.e. an init a container host started
static bool is_child_pidns_init(struct task_struct *t)
{
    struct pid_namespace *ns = task_active_pid_ns(t);

    return ns && ns != &init_pid_ns && ksu_pidns_owned_by_host(ns) && task_pid_nr_ns(t, ns) == 1;
}

bool ksu_pidns_may_be_android_init(struct task_struct *t)
{
    if (ksu_pidns_decided())
        return ksu_is_android_init(t);

    // Global pid 1 is Android's init on a phone, but only a host in child mode
    if (t->pid == 1)
        return ksu_pidns_mode != KSU_PIDNS_CHILD;
    return is_child_pidns_init(t);
}

bool ksu_pidns_handle_init_exec(void)
{
    struct pid_namespace *ns;

    if (ksu_pidns_decided())
        return false;

    // Only an init re-execs itself for selinux_setup and second_stage
    ns = task_active_pid_ns(current);
    if (task_pid_nr_ns(current, ns) != 1)
        return false;

    // In child mode the host's init is never Android's
    if (ns == &init_pid_ns && ksu_pidns_mode == KSU_PIDNS_CHILD)
        return false;

    return ksu_pidns_bind(ns, "init exec");
}

// Global pid 1 already runs in init's SELinux domain, i.e. it is Android's
// second stage init: a phone, maybe with the loader in a nested namespace or
// init itself loading the module from init.rc. A container host is not.
static bool __init global_init_is_android(void)
{
    const struct cred *cred = NULL;
    struct task_struct *t;
    bool ret;

    rcu_read_lock();
    t = pid_task(find_pid_ns(1, &init_pid_ns), PIDTYPE_PID);
    if (t)
        cred = get_task_cred(t);
    rcu_read_unlock();

    if (!cred)
        return false;
    ret = is_init(cred);
    put_cred(cred);
    return ret;
}

/*
 * A load from pid 1 of the loader's namespace happens before Android's init
 * runs: ksuinit, or a container host that has yet to start Android. In child
 * mode the host may load the module from any of its processes, so only a
 * loader inside a child namespace (ksud in a running Android) is a late load.
 * Called after ksu_selinux_inode_init(), global_init_is_android() needs it.
 */
bool __init ksu_pidns_is_late_load(void)
{
    struct pid_namespace *ns = task_active_pid_ns(current);

    if (!ksu_kernel_has_pidns())
        return current->pid != 1;
    if (ns != &init_pid_ns && ksu_pidns_mode != KSU_PIDNS_INIT) {
        // pid 1 of a nested namespace is ksuinit in a container only while
        // Android has yet to run; on a booted phone it is a late load
        if (ksu_pidns_mode == KSU_PIDNS_AUTO && global_init_is_android())
            return true;
        return task_pid_nr_ns(current, ns) != 1;
    }
    if (ns == &init_pid_ns && ksu_pidns_mode == KSU_PIDNS_CHILD)
        return false;
    return current->pid != 1;
}

void __init ksu_pidns_init(bool late_load)
{
    struct pid_namespace *ns = task_active_pid_ns(current);

    pr_info("pidns: mode %s\n", ksu_pidns_mode_names[ksu_pidns_mode]);

    if (!ksu_kernel_has_pidns()) {
        if (ksu_pidns_mode == KSU_PIDNS_CHILD)
            pr_warn("pidns: kernel has no CONFIG_PID_NS, ignoring pidns=child\n");
        ksu_pidns_bind(&init_pid_ns, "no CONFIG_PID_NS");
        return;
    }

    switch (ksu_pidns_mode) {
    case KSU_PIDNS_INIT:
        ksu_pidns_bind(&init_pid_ns, "pidns=init");
        break;
    case KSU_PIDNS_CHILD:
        // Set before any hook runs and never cleared: a decided namespace is
        // a child one in this mode, so the flag only matters until then
        WRITE_ONCE(ksu_pidns_child_only, true);
        // ksuinit or ksud inside the container; a host loader waits for init
        if (ns != &init_pid_ns)
            ksu_pidns_bind(ns, "loader");
        break;
    default:
        if (global_init_is_android()) {
            ksu_pidns_bind(&init_pid_ns, "global init");
        } else if (late_load || ns != &init_pid_ns) {
            // A late loader runs inside Android, so does ksuinit in a container
            if (ns == &init_pid_ns)
                pr_warn("pidns: global pid 1 is not Android's init, use pidns=child on a container host\n");
            ksu_pidns_bind(ns, "loader");
        }
        // Otherwise wait for Android's init: on a phone that is global pid 1,
        // which loads the module from first stage or runs a built-in one
        break;
    }
}

struct task_struct *ksu_get_android_init(void)
{
    struct task_struct *t;

    // pidns=child before Android's init showed up: global pid 1 is the host's
    if (ksu_pidns_excludes_init_ns() && !ksu_android_in_child_pidns())
        return NULL;

    // A dead namespace keeps a stale child_reaper, look the pid up instead
    rcu_read_lock();
    t = get_pid_task(find_pid_ns(1, ksu_android_pidns()), PIDTYPE_PID);
    rcu_read_unlock();

    return t;
}

void __exit ksu_pidns_exit(void)
{
    // All hooks and deferred work are gone by now, nothing reads it anymore
    struct pid_namespace *ns = xchg(&ksu_android_pidns_ptr, &init_pid_ns);

    if (ns != &init_pid_ns)
        ksu_unpin_pidns(ns);
}
