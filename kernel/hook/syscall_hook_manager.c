#include "linux/printk.h"
#include <linux/kprobes.h>
#include <linux/tracepoint.h>
#include <asm/syscall.h>
#include <linux/ptrace.h>
#include <linux/slab.h>
#include <trace/events/syscalls.h>

#include <linux/version.h>
#include <linux/sched/task_stack.h>
#include <linux/compat.h>

#include "arch.h"
#include "infra/symbol_resolver.h"
#include "klog.h" // IWYU pragma: keep
#include "hook/syscall_hook_manager.h"
#include "hook/tp_marker.h"
#include "feature/sucompat.h"
#include "hook/setuid_hook.h"
#include "hook/syscall_hook.h"
#include "hook/syscall_event_bridge.h"
#if defined(__riscv)
#include "hook/riscv64/syscall_regs.h"
#endif

#if defined(CONFIG_HAVE_SYSCALL_TRACEPOINTS) && defined(CONFIG_TRACEPOINTS)
// sys_enter handler: redirect hooked syscalls to the dispatcher
static void ksu_sys_enter_handler(void *data, struct pt_regs *regs, long id)
{
    if (!ksu_task_marked(current))
        return;

#if defined(__x86_64__)
    if (unlikely(in_compat_syscall()))
#elif defined(__aarch64__) || defined(__riscv)
    if (unlikely(is_compat_task()))
#endif
        return;

    if (ksu_dispatcher_nr < 0)
        return;

    if (ksu_has_syscall_hook(id)) {
        struct pt_regs *current_regs = task_pt_regs(current);

#if defined(__x86_64__)
        // Stash the original syscall number in ax.
        // We use ax because it currently just holds -ENOSYS and is safe to overwrite.
        current_regs->ax = id;
        current_regs->orig_ax = ksu_dispatcher_nr;
#elif defined(__aarch64__)
        PT_REGS_ORIG_SYSCALL(current_regs) = id;
        current_regs->syscallno = ksu_dispatcher_nr;
#elif defined(__riscv)
        /* orig_a0 retains argument zero; a0 is the -ENOSYS return slot. */
        ksu_riscv_redirect_syscall(current_regs, id, ksu_dispatcher_nr);
#endif
    }
}

static bool sys_enter_registered;

#ifdef CONFIG_KRETPROBES
enum {
    TP_ADD_PROBE,
    TP_REMOVE_PROBE,
    TP_PROBE_COUNT,
};

static struct kretprobe *tp_probes;
static unsigned int pending_changes;
static bool tracking;

static void update_marker_mode_locked(void)
{
    struct tracepoint_func *enter;
    bool ksu_only_listener;

    if (!tracking || pending_changes)
        return;

    // Both events share one syscall flag, even when only sys_exit has another listener
    rcu_read_lock();
    enter = rcu_dereference(__tracepoint_sys_enter.funcs);
    // func_add() reserves one extra slot for a NULL function
    // https://android.googlesource.com/kernel/common/+/1db959352f7b544304ad8dd38caa13a75cde388d/kernel/tracepoint.c#204
    // Check that enter[0].func is ours, then use the same test as nr_func_state()
    // A NULL enter[1].func means there is no second callback
    // https://android.googlesource.com/kernel/common/+/1db959352f7b544304ad8dd38caa13a75cde388d/kernel/tracepoint.c#301
    ksu_only_listener = false;
    if (enter && READ_ONCE(enter[0].func) == ksu_sys_enter_handler) {
        ksu_only_listener = !READ_ONCE(enter[1].func) && !rcu_access_pointer(__tracepoint_sys_exit.funcs);
    }
    rcu_read_unlock();

    ksu_set_only_listener_locked(ksu_only_listener);
}

static int tp_change_begin(struct kretprobe_instance *ri, struct pt_regs *regs)
{
    struct tracepoint *tp = (struct tracepoint *)PT_REGS_PARM1(regs);
    unsigned long flags;

    if (tp != &__tracepoint_sys_enter && tp != &__tracepoint_sys_exit)
        return 1;

    // Restore all threads before the kernel publishes a new probe
    ksu_tp_marker_lock(&flags);
    pending_changes++;
    ksu_set_only_listener_locked(false);
    ksu_tp_marker_unlock(&flags);
    return 0;
}

static int tp_change_end(struct kretprobe_instance *ri, struct pt_regs *regs)
{
    unsigned long flags;

    ksu_tp_marker_lock(&flags);
    pending_changes--;
    update_marker_mode_locked();
    ksu_tp_marker_unlock(&flags);
    return 0;
}

static void free_tp_probes(unsigned int count)
{
    while (count)
        unregister_kretprobe(&tp_probes[--count]);
    kfree(tp_probes);
    tp_probes = NULL;
}

static void remove_tp_probes(void)
{
    unsigned long flags;

    if (!tp_probes)
        return;

    ksu_tp_marker_lock(&flags);
    tracking = false;
    ksu_set_only_listener_locked(false);
    ksu_tp_marker_unlock(&flags);

    free_tp_probes(TP_PROBE_COUNT);
}

static void __init init_tp_probes(void)
{
    const char *add_name = "tracepoint_add_func";
    unsigned int i;
    int ret;

    // LTO can inline the public registration functions into ftrace and BPF
    // GKI 5.10.43 instead inlines tracepoint_add_func into its only caller
    // https://android.googlesource.com/kernel/common/+/142d4b0ce255c0faeee56eb76cd789e9ebcd9365/kernel/tracepoint.c#390
    if (!find_kernel_symbol_exact(add_name)) {
        // The prio probe alone would miss BPF when it uses the may_exist path
        if (find_kernel_symbol_exact("tracepoint_probe_register_prio_may_exist"))
            goto shared;
        add_name = "tracepoint_probe_register_prio";
    }

    tp_probes = kcalloc(TP_PROBE_COUNT, sizeof(*tp_probes), GFP_KERNEL);
    if (!tp_probes)
        goto shared;

    tp_probes[TP_ADD_PROBE].kp.symbol_name = add_name;
    tp_probes[TP_REMOVE_PROBE].kp.symbol_name = "tracepoint_probe_unregister";

    // syscall_regfunc misses additional probes on an already enabled event
    for (i = 0; i < TP_PROBE_COUNT; i++) {
        struct kretprobe *rp = &tp_probes[i];

        rp->entry_handler = tp_change_begin;
        rp->handler = tp_change_end;
        ret = register_kretprobe(rp);
        if (ret) {
            pr_warn("hook_manager: cannot track %s: %d\n", rp->kp.symbol_name, ret);
            free_tp_probes(i);
            goto shared;
        }
    }
    return;

shared:
    pr_warn("hook_manager: cannot track syscall probes, keeping syscall tracing enabled for all tasks\n");
}

static void __init start_tp_tracking(void)
{
    unsigned long flags;

    if (!tp_probes)
        return;

    ksu_tp_marker_lock(&flags);
    tracking = true;
    update_marker_mode_locked();
    ksu_tp_marker_unlock(&flags);
}
#else
static void __init init_tp_probes(void)
{
    pr_warn("hook_manager: no kretprobes, keeping syscall tracing enabled for all tasks\n");
}

static inline void start_tp_tracking(void)
{
}
static inline void remove_tp_probes(void)
{
}
#endif

static void __init ksu_register_sys_enter(void)
{
    int ret;

    init_tp_probes();
    // Before the scan, so that no new pid namespace init falls in between:
    // catch Android's init if a container host starts it in one
    ksu_mark_pidns_inits_start();
    ksu_mark_running_process();
    ret = register_trace_prio_sys_enter(ksu_sys_enter_handler, NULL, INT_MIN);
    if (ret) {
        pr_err("hook_manager: failed to register sys_enter tracepoint: %d\n", ret);
        ksu_mark_pidns_inits_stop();
        tracepoint_synchronize_unregister();
        remove_tp_probes();
        ksu_unmark_all_process();
        return;
    }

    sys_enter_registered = true;
    start_tp_tracking();
    pr_info("hook_manager: sys_enter tracepoint registered\n");
}
#endif

void __init ksu_syscall_hook_manager_init(void)
{
    pr_info("hook_manager: ksu_hook_manager_init called\n");

    // Register syscall hooks via dispatcher
    ksu_register_syscall_hook(__NR_setresuid, ksu_hook_setresuid);
    ksu_register_syscall_hook(__NR_execve, ksu_hook_execve);
    ksu_register_syscall_hook(__NR_execveat, ksu_hook_execveat);
    ksu_register_syscall_hook(__NR_newfstatat, ksu_hook_newfstatat);
    ksu_register_syscall_hook(__NR_faccessat, ksu_hook_faccessat);

#if defined(CONFIG_HAVE_SYSCALL_TRACEPOINTS) && defined(CONFIG_TRACEPOINTS)
    ksu_register_sys_enter();
#endif

    ksu_setuid_hook_init();
    ksu_sucompat_init();
}

void __exit ksu_syscall_hook_manager_exit(void)
{
    pr_info("hook_manager: ksu_hook_manager_exit called\n");
#if defined(CONFIG_HAVE_SYSCALL_TRACEPOINTS) && defined(CONFIG_TRACEPOINTS)
    if (sys_enter_registered) {
        ksu_mark_pidns_inits_stop();
        remove_tp_probes();
        unregister_trace_sys_enter(ksu_sys_enter_handler, NULL);
        tracepoint_synchronize_unregister();
        ksu_unmark_all_process();
        pr_info("hook_manager: sys_enter tracepoint unregistered\n");
    }
#endif

    ksu_unregister_syscall_hook(__NR_setresuid);
    ksu_unregister_syscall_hook(__NR_execve);
    ksu_unregister_syscall_hook(__NR_execveat);
    ksu_unregister_syscall_hook(__NR_newfstatat);
    ksu_unregister_syscall_hook(__NR_faccessat);

    ksu_syscall_hook_exit();

    ksu_sucompat_exit();
    ksu_setuid_hook_exit();
}
