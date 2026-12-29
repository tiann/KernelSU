#ifndef __KSU_H_UID_POLICY
#define __KSU_H_UID_POLICY

#include <linux/mutex.h>
#include <linux/types.h>
#include <linux/uaccess.h>

/* Serializes profile and manager changes with snapshots. */
extern struct mutex ksu_uid_policy_mutex;

u64 ksu_uid_policy_generation(void);
/* Caller holds ksu_uid_policy_mutex. Wake readers after releasing it. */
void ksu_uid_policy_changed(void);
void ksu_uid_policy_notify(void);

int ksu_uid_policy_get_snapshot(void __user *arg);
int ksu_uid_policy_get_event_fd(void __user *arg);

#endif
