/* SPDX-License-Identifier: GPL-2.0 */
#ifndef __KSU_SE_QI_H
#define __KSU_SE_QI_H

#include <linux/errno.h>
#include <linux/types.h>

struct selinux_policy;

#define KSU_QI_SU_DOMAIN "su"
#define KSU_QI_SU_CONTEXT "u:r:su:s0"

#ifdef CONFIG_KSU_SE_QI

bool ksu_qi_active(void);

int ksu_qi_apply_kernelsu_rules(void);

int ksu_qi_handle_sepolicy_begin(struct selinux_policy **new_pol, struct selinux_policy **old_pol);
void ksu_qi_handle_sepolicy_commit(struct selinux_policy *new_pol, struct selinux_policy *old_pol);
void ksu_qi_handle_sepolicy_abort(struct selinux_policy *new_pol);

const char *ksu_qi_map_domain(const char *domain);
int ksu_qi_ctx_to_sid_force(const char *ctx, u32 len, u32 *sid);
void ksu_qi_late_load_sanitize(void);

#else /* !CONFIG_KSU_SE_QI */

static inline bool ksu_qi_active(void)
{
    return false;
}

static inline int ksu_qi_apply_kernelsu_rules(void)
{
    return -ENOSYS;
}

static inline int ksu_qi_handle_sepolicy_begin(struct selinux_policy **new_pol, struct selinux_policy **old_pol)
{
    return -ENOSYS;
}

static inline void ksu_qi_handle_sepolicy_commit(struct selinux_policy *new_pol, struct selinux_policy *old_pol)
{
}

static inline void ksu_qi_handle_sepolicy_abort(struct selinux_policy *new_pol)
{
}

static inline const char *ksu_qi_map_domain(const char *domain)
{
    return domain;
}

static inline int ksu_qi_ctx_to_sid_force(const char *ctx, u32 len, u32 *sid)
{
    return -ENOSYS;
}

static inline void ksu_qi_late_load_sanitize(void)
{
}

#endif /* CONFIG_KSU_SE_QI */

#endif /* __KSU_SE_QI_H */
