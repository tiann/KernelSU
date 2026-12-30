/* SPDX-License-Identifier: GPL-2.0 */
#ifndef __KSU_QI_INTERNAL_H
#define __KSU_QI_INTERNAL_H

#include <linux/types.h>
#include <linux/version.h>
#include <linux/rcupdate.h>
#include <linux/fs.h>

#include "security.h"
#include "avc.h"
#include "objsec.h"
#include "flask.h"
#include "av_permissions.h"
#include "ss/services.h"
#include "ss/policydb.h"
#include "ss/sidtab.h"
#include "ss/context.h"
#include "ss/ebitmap.h"
#include "ss/avtab.h"
#include "ss/symtab.h"

#include "feature/se_qi.h"

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 4, 0)
extern int avc_ss_reset(u32 seqno);

static inline int qi_avc_ss_reset(u32 seqno)
{
    return avc_ss_reset(seqno);
}

static inline bool qi_selinux_initialized(void)
{
    return selinux_initialized();
}
#else
extern int avc_ss_reset(struct selinux_avc *avc, u32 seqno);

static inline int qi_avc_ss_reset(u32 seqno)
{
    return avc_ss_reset(selinux_state.avc, seqno);
}

static inline bool qi_selinux_initialized(void)
{
    return selinux_initialized(&selinux_state);
}
#endif

static inline u32 qi_current_sid(void)
{
#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
    const struct task_security_struct *tsec = selinux_cred(current_cred());
#else
    const struct cred_security_struct *tsec = selinux_cred(current_cred());
#endif
    return tsec ? tsec->sid : 0;
}

#ifdef CONFIG_KSU_SE_QI_INLINE
#define QI_PATCH_MAX_INSNS 5u
#define QI_TRAMP_WORDS 10u /* BTI JC + up to 5 saved + LDR X17 + RET X17 + u64 */

struct qi_inline_hook {
    unsigned long target;
    u32 saved[QI_PATCH_MAX_INSNS];
    u32 n_insns;
    bool active;
};
#endif

struct qi_syms {
    unsigned long security_compute_av;
    unsigned long security_compute_av_user;
    unsigned long security_compute_xperms_decision;
    void (*context_struct_compute_av)(struct policydb *policydb, struct context *scontext, struct context *tcontext,
                                      u16 tclass, struct av_decision *avd, struct extended_perms *xperms);
    struct sidtab_entry *(*sidtab_search_entry_force)(struct sidtab *s, u32 sid);
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 4, 0)
    int (*security_context_to_sid_force)(const char *scontext, u32 scontext_len, u32 *out_sid);
    int (*avc_has_perm)(u32 ssid, u32 tsid, u16 tclass, u32 requested, struct common_audit_data *auditdata);
#else
    int (*security_context_to_sid_force)(struct selinux_state *state, const char *scontext, u32 scontext_len,
                                         u32 *out_sid);
    int (*avc_has_perm)(struct selinux_state *state, u32 ssid, u32 tsid, u16 tclass, u32 requested,
                        struct common_audit_data *auditdata);
#endif
    void (*cond_compute_xperms)(struct avtab *ctab, struct avtab_key *key, struct extended_perms_decision *xpermd);
    void (*services_compute_xperms_decision)(struct extended_perms_decision *xpermd, struct avtab_node *node);
    void (*ebitmap_destroy)(struct ebitmap *e);
#ifdef CONFIG_KSU_SE_QI_INLINE
    int (*aarch64_insn_patch_text)(void *addrs[], u32 insns[], int cnt);
#endif
    const struct file_operations *sel_load_ops;
    const struct file_operations *sel_policy_ops;
    unsigned long sel_write_load;
    unsigned long sel_open_policy;
    unsigned long sel_release_policy;
    bool resolved;
};

extern struct qi_syms g_qi_syms;
extern struct selinux_policy __rcu *g_qi_shadow_pol;
extern struct selinux_policy *g_qi_live_base;
extern u32 g_qi_su_type;
extern u32 g_qi_su_sid;
extern u32 g_qi_base_types_nprim;
extern bool g_qi_armed;
extern bool g_qi_late_seqno_norm;

/* qi_patch.c */
#ifdef CONFIG_KSU_SE_QI_INLINE
int qi_inline_hook_install(struct qi_inline_hook *h, unsigned long target, void *replace, const u32 *tramp_slot,
                           const char *tag);
void qi_inline_hook_remove(struct qi_inline_hook *h, const char *tag);
#endif
int qi_patch_ptr_slot(void *slot, void *expected, void *replacement, const char *tag);

/* qi_decision.c */
int qi_decision_install_early_lsm(void);
void qi_decision_remove_early_lsm(void);
int qi_decision_install_runtime(void);
void qi_decision_remove_runtime(void);

/* qi_core.c */
int qi_absorb_load_blob(const void *data, size_t len);
int qi_serialize_shadow_policy(void **out_buf, size_t *out_len);

#endif /* __KSU_QI_INTERNAL_H */
