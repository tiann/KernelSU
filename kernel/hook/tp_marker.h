#ifndef __KSU_H_TP_MARKER
#define __KSU_H_TP_MARKER

#include <linux/sched.h>
#include <linux/thread_info.h>

// Keep KSU marks separate from the syscall flag shared by all tracepoint users
#define TIF_KSU_SYSCALL_TRACEPOINT_REDIRECT 62

static inline bool ksu_task_marked(struct task_struct *t)
{
    return test_tsk_thread_flag(t, TIF_KSU_SYSCALL_TRACEPOINT_REDIRECT);
}

void ksu_mark_task(struct task_struct *t, bool mark);
void ksu_unmark_current(void);
void ksu_mark_all_process(void);
void ksu_unmark_all_process(void);
void ksu_mark_running_process(void);

// Mark new pid namespace inits while Android's pid namespace is undecided
void ksu_mark_pidns_inits_start(void);
void ksu_mark_pidns_inits_stop(void);
// Android's pid namespace was just decided
void ksu_mark_handle_pidns_decided(void);

int ksu_get_task_mark(pid_t pid);
int ksu_set_task_mark(pid_t pid, bool mark);

void ksu_tp_marker_lock(unsigned long *flags);
void ksu_tp_marker_unlock(unsigned long *flags);
void ksu_set_only_listener_locked(bool only_listener);

#endif
