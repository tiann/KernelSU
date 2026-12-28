#ifndef __KSU_H_PIDNS
#define __KSU_H_PIDNS

#include <linux/pid.h>
#include <linux/pid_namespace.h>
#include <linux/sched.h>
#include <linux/types.h>

/*
 * Android normally runs in the initial pid namespace, with its init as global
 * pid 1. A container host can instead start Android's init as pid 1 of a child
 * pid namespace while the host itself keeps global pid 1. Everything KernelSU
 * calls "init" means Android's init, i.e. pid 1 of the namespace below, and
 * tasks outside that namespace (the container host) are not Android at all.
 *
 * Android's namespace is &init_pid_ns until it is decided, and it is decided
 * once: at load time when the loader runs inside Android, otherwise on the
 * first selinux_setup/second_stage exec of Android's init. A child namespace
 * stays pinned until the module exits.
 *
 * Child namespaces need CONFIG_PID_NS in the running kernel. That is checked
 * at load time rather than at build time, because a GKI/DDK build sees the GKI
 * configuration (no CONFIG_PID_NS) while a container host's kernel enables it.
 * Without it Android's namespace is decided as the initial one and every
 * helper here reduces to the plain global pid checks.
 */

extern struct pid_namespace *ksu_android_pidns_ptr;
extern bool ksu_pidns_child_only;

// The running kernel has CONFIG_PID_NS: only then does init_pid_ns get its
// proc ns operations
static inline bool ksu_kernel_has_pidns(void)
{
    return READ_ONCE(init_pid_ns.ns.ops) != NULL;
}

static inline struct pid_namespace *ksu_android_pidns(void)
{
    // Changes at most once, from &init_pid_ns to a namespace pinned until exit
    return READ_ONCE(ksu_android_pidns_ptr);
}

// pidns=child: nothing in the initial namespace is Android, even before
// Android's namespace is decided
static inline bool ksu_pidns_excludes_init_ns(void)
{
    return READ_ONCE(ksu_pidns_child_only);
}

static inline bool ksu_android_in_child_pidns(void)
{
    return ksu_android_pidns() != &init_pid_ns;
}

// @t is Android's init: pid 1 (the main thread) of Android's pid namespace
static inline bool ksu_is_android_init(struct task_struct *t)
{
    struct pid_namespace *ns = ksu_android_pidns();

    if (likely(ns == &init_pid_ns))
        return t->pid == 1 && !ksu_pidns_excludes_init_ns();
    return task_pid_nr_ns(t, ns) == 1;
}

// @t belongs to Android, i.e. its pid is visible in Android's pid namespace.
// With pidns=child nothing does until that namespace is decided.
// @t is current, or protected by RCU or tasklist_lock.
static inline bool ksu_task_in_android_pidns(struct task_struct *t)
{
    struct pid_namespace *ns = ksu_android_pidns();

    if (unlikely(ns != &init_pid_ns))
        return task_pid_nr_ns(t, ns) > 0;
    return !ksu_pidns_excludes_init_ns();
}

// Like ksu_task_in_android_pidns(), except that until pidns=child is decided
// any task in a child namespace qualifies: one of them may be about to become
// Android's init. Only for marking and for deciding, never to grant anything.
static inline bool ksu_task_may_be_in_android_pidns(struct task_struct *t)
{
    struct pid_namespace *ns = ksu_android_pidns();

    if (unlikely(ns == &init_pid_ns && ksu_pidns_excludes_init_ns())) {
        // NULL once an exiting task dropped its pid
        ns = task_active_pid_ns(t);
        return ns && ns != &init_pid_ns;
    }
    return ksu_task_in_android_pidns(t);
}

// Android's init with a reference held, NULL if it is gone or not known yet
struct task_struct *ksu_get_android_init(void);

// Whether Android's pid namespace is decided
bool ksu_pidns_decided(void);

// @t may be Android's init; before the namespace is decided this includes
// any pid 1 that could still turn out to be Android's init
bool ksu_pidns_may_be_android_init(struct task_struct *t);

// Called by Android's init for its selinux_setup/second_stage exec. Returns
// true if this call decided Android's pid namespace.
bool ksu_pidns_handle_init_exec(void);

bool ksu_pidns_is_late_load(void);
void ksu_pidns_init(bool late_load);
void ksu_pidns_exit(void);

#endif
