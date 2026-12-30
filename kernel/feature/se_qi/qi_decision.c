// SPDX-License-Identifier: GPL-2.0
/*
 * qi_decision: Zero-Live MAC decision plane + vtype setsecurity + /load shield.
 */
#include <linux/kernel.h>
#include <linux/slab.h>
#include <linux/vmalloc.h>
#include <linux/uaccess.h>
#include <linux/cred.h>
#include <linux/capability.h>
#include <linux/xattr.h>
#include <linux/fs.h>
#include <linux/spinlock.h>
#include <linux/string.h>

#include "klog.h"
#include "hook/lsm_hook.h"
#include "selinux/selinux.h"
#include "qi_internal.h"
#ifdef CONFIG_KSU_SE_QI_KPROBE
#include <linux/kprobes.h>
#include <asm/ptrace.h>
#endif

#ifdef CONFIG_KSU_SE_QI_INLINE
/* ---------- Executable backup trampolines in module .text ---------- */

static const u32 qi_compute_av_tramp[QI_TRAMP_WORDS] __attribute__((section(".text"), aligned(64), used)) = { 0 };
static const u32 qi_compute_av_user_tramp[QI_TRAMP_WORDS] __attribute__((section(".text"), aligned(64), used)) = { 0 };
static const u32 qi_compute_xperms_tramp[QI_TRAMP_WORDS] __attribute__((section(".text"), aligned(64), used)) = { 0 };

static struct qi_inline_hook g_hook_compute_av;
static struct qi_inline_hook g_hook_compute_av_user;
static struct qi_inline_hook g_hook_compute_xperms;

/* ---------- __nocfi indirect call wrappers (kCFI + BTI safe) ---------- */

typedef void (*qi_compute_av_fn)(u32, u32, u16, struct av_decision *, struct extended_perms *);
static inline void __nocfi qi_call_orig_compute_av(u32 ssid, u32 tsid, u16 orig_tclass, struct av_decision *avd,
                                                   struct extended_perms *xperms)
{
    ((qi_compute_av_fn)(unsigned long)qi_compute_av_tramp)(ssid, tsid, orig_tclass, avd, xperms);
}

typedef void (*qi_compute_av_user_fn)(u32, u32, u16, struct av_decision *);
static inline void __nocfi qi_call_orig_compute_av_user(u32 ssid, u32 tsid, u16 tclass, struct av_decision *avd)
{
    ((qi_compute_av_user_fn)(unsigned long)qi_compute_av_user_tramp)(ssid, tsid, tclass, avd);
}

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 17, 0)
typedef void (*qi_compute_xperms_fn)(u32, u32, u16, u8, u8, struct extended_perms_decision *);
static inline void __nocfi qi_call_orig_xperms(u32 ssid, u32 tsid, u16 orig_tclass, u8 driver, u8 base_perm,
                                               struct extended_perms_decision *xpermd)
{
    ((qi_compute_xperms_fn)(unsigned long)qi_compute_xperms_tramp)(ssid, tsid, orig_tclass, driver, base_perm, xpermd);
}
#else
typedef void (*qi_compute_xperms_fn)(u32, u32, u16, u8, struct extended_perms_decision *);
static inline void __nocfi qi_call_orig_xperms(u32 ssid, u32 tsid, u16 orig_tclass, u8 driver,
                                               struct extended_perms_decision *xpermd)
{
    ((qi_compute_xperms_fn)(unsigned long)qi_compute_xperms_tramp)(ssid, tsid, orig_tclass, driver, xpermd);
}
#endif

#endif /* CONFIG_KSU_SE_QI_INLINE */

static inline struct sidtab_entry *__nocfi qi_call_sidtab_force(struct sidtab *s, u32 sid)
{
    return g_qi_syms.sidtab_search_entry_force(s, sid);
}

static inline void __nocfi qi_call_context_compute_av(struct policydb *pdb, struct context *sctx, struct context *tctx,
                                                      u16 tclass, struct av_decision *avd,
                                                      struct extended_perms *xperms)
{
    g_qi_syms.context_struct_compute_av(pdb, sctx, tctx, tclass, avd, xperms);
}

static inline void __nocfi qi_call_services_xperms(struct extended_perms_decision *xpermd, struct avtab_node *node)
{
    g_qi_syms.services_compute_xperms_decision(xpermd, node);
}

static inline void __nocfi qi_call_cond_xperms(struct avtab *ctab, struct avtab_key *key,
                                               struct extended_perms_decision *xpermd)
{
    g_qi_syms.cond_compute_xperms(ctab, key, xpermd);
}

static inline void __nocfi qi_call_ebitmap_destroy(struct ebitmap *e)
{
    if (e && e->node && g_qi_syms.ebitmap_destroy)
        g_qi_syms.ebitmap_destroy(e);
}

static inline int __nocfi qi_call_avc_has_perm(u32 ssid, u32 tsid, u16 tclass, u32 req)
{
    if (!g_qi_syms.avc_has_perm)
        return -ENOSYS;
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 4, 0)
    return g_qi_syms.avc_has_perm(ssid, tsid, tclass, req, NULL);
#else
    return g_qi_syms.avc_has_perm(&selinux_state, ssid, tsid, tclass, req, NULL);
#endif
}

/* ---------- Atomic-safe vtype context parser ---------- */

static inline void qi_context_destroy(struct context *ctx)
{
    qi_call_ebitmap_destroy(&ctx->range.level[0].cat);
    qi_call_ebitmap_destroy(&ctx->range.level[1].cat);
    ctx->range.level[0].cat.node = NULL;
    ctx->range.level[0].cat.highbit = 0;
    ctx->range.level[1].cat.node = NULL;
    ctx->range.level[1].cat.highbit = 0;
}

static int qi_parse_mls_level(struct policydb *pdb, char *lvl_str, struct mls_level *lvl)
{
    struct level_datum *ld;
    char *colon, *cats, *tok;

    ebitmap_init(&lvl->cat);
    colon = strchr(lvl_str, ':');
    if (colon)
        *colon++ = '\0';

    ld = symtab_search(&pdb->p_levels, lvl_str);
    if (!ld)
        return -EINVAL;
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 15, 0)
    lvl->sens = ld->level.sens;
#else
    if (!ld->level)
        return -EINVAL;
    lvl->sens = ld->level->sens;
#endif
    if (!colon || !*colon)
        return 0;

    cats = colon;
    while ((tok = strsep(&cats, ",")) != NULL) {
        char *dot;
        struct cat_datum *c1, *c2;
        u32 b, b_end;

        if (!*tok)
            continue;
        dot = strchr(tok, '.');
        if (dot) {
            *dot++ = '\0';
            c1 = symtab_search(&pdb->p_cats, tok);
            c2 = symtab_search(&pdb->p_cats, dot);
            if (!c1 || !c2 || c1->value == 0 || c2->value < c1->value)
                goto err;
            b = c1->value - 1;
            b_end = c2->value - 1;
        } else {
            c1 = symtab_search(&pdb->p_cats, tok);
            if (!c1 || c1->value == 0)
                goto err;
            b = c1->value - 1;
            b_end = b;
        }
        for (; b <= b_end; b++) {
            if (ebitmap_set_bit(&lvl->cat, b, 1))
                goto err;
        }
    }
    return 0;
err:
    qi_call_ebitmap_destroy(&lvl->cat);
    return -EINVAL;
}

static int qi_parse_vtype_ctx(struct policydb *pdb, const char *str, u32 len, struct context *ctx)
{
    char buf[256];
    char *p, *user_s, *role_s, *type_s, *mls_s, *dash;
    struct user_datum *ud;
    struct role_datum *rd;
    struct type_datum *td;
    u32 n;

    memset(ctx, 0, sizeof(*ctx));
    if (!str || !len || len >= sizeof(buf))
        return -EINVAL;

    n = len;
    memcpy(buf, str, n);
    buf[n] = '\0';
    while (n > 0 && buf[n - 1] == '\0')
        n--;
    if (n < 7 || memchr(buf, '\0', n))
        return -EINVAL;

    p = buf;
    user_s = strsep(&p, ":");
    role_s = strsep(&p, ":");
    type_s = strsep(&p, ":");
    mls_s = p;
    if (!user_s || !role_s || !type_s || !*user_s || !*role_s || !*type_s)
        return -EINVAL;

    ud = symtab_search(&pdb->p_users, user_s);
    rd = symtab_search(&pdb->p_roles, role_s);
    td = symtab_search(&pdb->p_types, type_s);
    if (!ud || !rd || !td || td->attribute)
        return -EINVAL;

    ctx->user = ud->value;
    ctx->role = rd->value;
    ctx->type = td->value;

    if (!pdb->mls_enabled)
        return 0;
    if (!mls_s || !*mls_s)
        return -EINVAL;

    dash = strchr(mls_s, '-');
    if (dash) {
        *dash++ = '\0';
        if (qi_parse_mls_level(pdb, mls_s, &ctx->range.level[0]))
            return -EINVAL;
        if (qi_parse_mls_level(pdb, dash, &ctx->range.level[1])) {
            qi_context_destroy(ctx);
            return -EINVAL;
        }
    } else {
        if (qi_parse_mls_level(pdb, mls_s, &ctx->range.level[0]))
            return -EINVAL;
        ctx->range.level[1].sens = ctx->range.level[0].sens;
        ebitmap_init(&ctx->range.level[1].cat);
        if (ctx->range.level[0].cat.node) {
            struct ebitmap_node *enode;
            unsigned int bit;

            ebitmap_for_each_positive_bit(&ctx->range.level[0].cat, enode, bit)
            {
                if (ebitmap_set_bit(&ctx->range.level[1].cat, bit, 1)) {
                    qi_context_destroy(ctx);
                    return -ENOMEM;
                }
            }
        }
    }
    return 0;
}

static int qi_resolve_sid(struct policydb *spdb, struct sidtab *live_sidtab, u32 sid, struct context *scratch,
                          struct context **out_ctx, bool *out_dyn, bool *out_hidden)
{
    struct sidtab_entry *entry;

    entry = qi_call_sidtab_force(live_sidtab, sid);
    if (unlikely(!entry))
        return -EINVAL;

    if (likely(!entry->context.len)) {
        if (unlikely(!entry->context.type || entry->context.type > spdb->p_types.nprim))
            return -EINVAL;
        *out_ctx = &entry->context;
        *out_dyn = false;
        if (unlikely(entry->context.type == g_qi_su_type))
            *out_hidden = true;
        return 0;
    }

    if (qi_parse_vtype_ctx(spdb, entry->context.str, entry->context.len, scratch) == 0) {
        *out_ctx = scratch;
        *out_dyn = true;
        *out_hidden = true;
        return 0;
    }

    entry = qi_call_sidtab_force(live_sidtab, SECINITSID_UNLABELED);
    if (unlikely(!entry || !entry->context.type || entry->context.type > spdb->p_types.nprim))
        return -EINVAL;
    *out_ctx = &entry->context;
    *out_dyn = false;
    return 0;
}

static inline u16 qi_unmap_class(const struct selinux_map *map, u16 tclass)
{
    if (tclass < map->size)
        return map->mapping[tclass].value;
    return tclass;
}

static void qi_map_decision(const struct selinux_map *map, u16 tclass, struct av_decision *avd, int allow_unknown)
{
    if (tclass < map->size) {
        const struct selinux_mapping *mapping = &map->mapping[tclass];
        unsigned int i, n = mapping->num_perms;
        u32 result;

        for (i = 0, result = 0; i < n; i++) {
            if (avd->allowed & mapping->perms[i])
                result |= (u32)1 << i;
            if (allow_unknown && !mapping->perms[i])
                result |= (u32)1 << i;
        }
        avd->allowed = result;

        for (i = 0, result = 0; i < n; i++)
            if (avd->auditallow & mapping->perms[i])
                result |= (u32)1 << i;
        avd->auditallow = result;

        for (i = 0, result = 0; i < n; i++) {
            if (avd->auditdeny & mapping->perms[i])
                result |= (u32)1 << i;
            if (!allow_unknown && !mapping->perms[i])
                result |= (u32)1 << i;
        }
        for (; i < (sizeof(u32) * 8); i++)
            result |= (u32)1 << i;
        avd->auditdeny = result;
    }
}

/* ---------- Shared shadow decision cores (INLINE + KPROBE) ---------- */

static bool qi_compute_av_shadow(u32 ssid, u32 tsid, u16 orig_tclass, struct av_decision *avd,
                                 struct extended_perms *xperms)
{
    struct selinux_policy *live_pol, *shadow_pol;
    struct policydb *spdb;
    struct context sscratch, tscratch;
    struct context *sctx = NULL, *tctx = NULL;
    bool s_dyn = false, t_dyn = false, hidden = false;
    u16 tclass;

    rcu_read_lock();
    shadow_pol = rcu_dereference(g_qi_shadow_pol);
    live_pol = rcu_dereference(selinux_state.policy);
    if (unlikely(!shadow_pol || !live_pol || !qi_selinux_initialized() || live_pol != READ_ONCE(g_qi_live_base))) {
        rcu_read_unlock();
        return false;
    }

    avd->allowed = 0;
    avd->auditallow = 0;
    avd->auditdeny = 0xffffffffu;
    avd->seqno = live_pol->latest_granting;
    avd->flags = 0;
    xperms->len = 0;

    spdb = &shadow_pol->policydb;

    if (qi_resolve_sid(spdb, live_pol->sidtab, ssid, &sscratch, &sctx, &s_dyn, &hidden))
        goto out;

    if (ebitmap_get_bit(&spdb->permissive_map, sctx->type))
        avd->flags |= AVD_FLAGS_PERMISSIVE;
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 17, 0)
    if (ebitmap_get_bit(&spdb->neveraudit_map, sctx->type))
        avd->flags |= AVD_FLAGS_NEVERAUDIT;
    if (avd->flags == (AVD_FLAGS_PERMISSIVE | AVD_FLAGS_NEVERAUDIT)) {
        avd->allowed = 0xffffffffu;
        goto out;
    }
#endif

    if (qi_resolve_sid(spdb, live_pol->sidtab, tsid, &tscratch, &tctx, &t_dyn, &hidden))
        goto out;

    tclass = qi_unmap_class(&live_pol->map, orig_tclass);
    if (unlikely(orig_tclass && !tclass)) {
        if (spdb->allow_unknown)
            avd->allowed = 0xffffffffu;
        goto out;
    }

    qi_call_context_compute_av(spdb, sctx, tctx, tclass, avd, xperms);
    qi_map_decision(&live_pol->map, orig_tclass, avd, spdb->allow_unknown);

out:
    if (unlikely(s_dyn))
        qi_context_destroy(&sscratch);
    if (unlikely(t_dyn))
        qi_context_destroy(&tscratch);
    rcu_read_unlock();
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 17, 0)
    if (avd->flags & AVD_FLAGS_NEVERAUDIT) {
        avd->auditallow = 0;
        avd->auditdeny = 0;
    }
#endif
    if (unlikely(hidden)) {
        avd->auditallow = 0;
        avd->auditdeny = 0;
    }
    return true;
}

static bool qi_compute_av_user_shadow(u32 ssid, u32 tsid, u16 tclass, struct av_decision *avd)
{
    struct selinux_policy *live_pol, *shadow_pol;
    struct policydb *spdb;
    struct context sscratch, tscratch;
    struct context *sctx = NULL, *tctx = NULL;
    bool s_dyn = false, t_dyn = false, hidden = false;

    if (likely(current_uid().val >= 10000))
        return false;

    rcu_read_lock();
    shadow_pol = rcu_dereference(g_qi_shadow_pol);
    live_pol = rcu_dereference(selinux_state.policy);
    if (unlikely(!shadow_pol || !live_pol || !qi_selinux_initialized() || live_pol != READ_ONCE(g_qi_live_base))) {
        rcu_read_unlock();
        return false;
    }

    avd->allowed = 0;
    avd->auditallow = 0;
    avd->auditdeny = 0xffffffffu;
    avd->seqno = unlikely(READ_ONCE(g_qi_late_seqno_norm)) ? 1u : live_pol->latest_granting;
    avd->flags = 0;

    spdb = &shadow_pol->policydb;

    if (qi_resolve_sid(spdb, live_pol->sidtab, ssid, &sscratch, &sctx, &s_dyn, &hidden))
        goto out;
    if (ebitmap_get_bit(&spdb->permissive_map, sctx->type))
        avd->flags |= AVD_FLAGS_PERMISSIVE;
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 17, 0)
    if (ebitmap_get_bit(&spdb->neveraudit_map, sctx->type))
        avd->flags |= AVD_FLAGS_NEVERAUDIT;
    if (avd->flags == (AVD_FLAGS_PERMISSIVE | AVD_FLAGS_NEVERAUDIT)) {
        avd->allowed = 0xffffffffu;
        goto out;
    }
#endif
    if (qi_resolve_sid(spdb, live_pol->sidtab, tsid, &tscratch, &tctx, &t_dyn, &hidden))
        goto out;

    if (unlikely(!tclass)) {
        if (spdb->allow_unknown)
            avd->allowed = 0xffffffffu;
        goto out;
    }
    if (unlikely(tclass > spdb->p_classes.nprim))
        goto out;

    qi_call_context_compute_av(spdb, sctx, tctx, tclass, avd, NULL);

out:
    if (unlikely(s_dyn))
        qi_context_destroy(&sscratch);
    if (unlikely(t_dyn))
        qi_context_destroy(&tscratch);
    rcu_read_unlock();
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 17, 0)
    if (avd->flags & AVD_FLAGS_NEVERAUDIT) {
        avd->auditallow = 0;
        avd->auditdeny = 0;
    }
#endif
    if (unlikely(hidden)) {
        avd->auditallow = 0;
        avd->auditdeny = 0;
    }
    return true;
}

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 17, 0)
static bool qi_compute_xperms_shadow(u32 ssid, u32 tsid, u16 orig_tclass, u8 driver, u8 base_perm,
                                     struct extended_perms_decision *xpermd)
#else
static bool qi_compute_xperms_shadow(u32 ssid, u32 tsid, u16 orig_tclass, u8 driver,
                                     struct extended_perms_decision *xpermd)
#endif
{
    struct selinux_policy *live_pol, *shadow_pol;
    struct policydb *spdb;
    struct context sscratch, tscratch;
    struct context *sctx = NULL, *tctx = NULL;
    struct avtab_key avkey;
    struct avtab_node *node;
    struct ebitmap *sattr, *tattr;
    struct ebitmap_node *snode, *tnode;
    bool s_dyn = false, t_dyn = false, hidden = false;
    unsigned int i, j;
    u16 tclass;

    rcu_read_lock();
    shadow_pol = rcu_dereference(g_qi_shadow_pol);
    live_pol = rcu_dereference(selinux_state.policy);
    if (unlikely(!shadow_pol || !live_pol || !qi_selinux_initialized() || live_pol != READ_ONCE(g_qi_live_base))) {
        rcu_read_unlock();
        return false;
    }

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 17, 0)
    xpermd->base_perm = base_perm;
#endif
    xpermd->driver = driver;
    xpermd->used = 0;
    memset(xpermd->allowed->p, 0, sizeof(xpermd->allowed->p));
    memset(xpermd->auditallow->p, 0, sizeof(xpermd->auditallow->p));
    memset(xpermd->dontaudit->p, 0, sizeof(xpermd->dontaudit->p));

    spdb = &shadow_pol->policydb;

    if (qi_resolve_sid(spdb, live_pol->sidtab, ssid, &sscratch, &sctx, &s_dyn, &hidden))
        goto out;
    if (qi_resolve_sid(spdb, live_pol->sidtab, tsid, &tscratch, &tctx, &t_dyn, &hidden))
        goto out;

    tclass = qi_unmap_class(&live_pol->map, orig_tclass);
    if (unlikely(orig_tclass && !tclass)) {
        if (spdb->allow_unknown)
            memset(xpermd->allowed->p, 0xff, sizeof(xpermd->allowed->p));
        goto out;
    }
    if (unlikely(!tclass || tclass > spdb->p_classes.nprim))
        goto out;

    avkey.target_class = tclass;
    avkey.specified = AVTAB_XPERMS;
    sattr = &spdb->type_attr_map_array[sctx->type - 1];
    tattr = &spdb->type_attr_map_array[tctx->type - 1];
    ebitmap_for_each_positive_bit(sattr, snode, i)
    {
        ebitmap_for_each_positive_bit(tattr, tnode, j)
        {
            avkey.source_type = i + 1;
            avkey.target_type = j + 1;
            for (node = avtab_search_node(&spdb->te_avtab, &avkey); node;
                 node = avtab_search_node_next(node, avkey.specified))
                qi_call_services_xperms(xpermd, node);
            qi_call_cond_xperms(&spdb->te_cond_avtab, &avkey, xpermd);
        }
    }

out:
    if (unlikely(s_dyn))
        qi_context_destroy(&sscratch);
    if (unlikely(t_dyn))
        qi_context_destroy(&tscratch);
    rcu_read_unlock();
    if (unlikely(hidden)) {
        memset(xpermd->auditallow->p, 0, sizeof(xpermd->auditallow->p));
        memset(xpermd->dontaudit->p, 0xff, sizeof(xpermd->dontaudit->p));
    }
    return true;
}

#ifdef CONFIG_KSU_SE_QI_INLINE
/* ---------- Backend A (ARM64 >= 6.6): .text inline trampolines ---------- */

static void qi_compute_av_replace(u32 ssid, u32 tsid, u16 orig_tclass, struct av_decision *avd,
                                  struct extended_perms *xperms)
{
    if (!qi_compute_av_shadow(ssid, tsid, orig_tclass, avd, xperms))
        qi_call_orig_compute_av(ssid, tsid, orig_tclass, avd, xperms);
}

static void qi_compute_av_user_replace(u32 ssid, u32 tsid, u16 tclass, struct av_decision *avd)
{
    if (!qi_compute_av_user_shadow(ssid, tsid, tclass, avd)) {
        qi_call_orig_compute_av_user(ssid, tsid, tclass, avd);
        if (unlikely(READ_ONCE(g_qi_late_seqno_norm) && avd && avd->seqno > 1u)) {
            rcu_read_lock();
            if (rcu_dereference(selinux_state.policy) == READ_ONCE(g_qi_live_base))
                avd->seqno = 1u;
            rcu_read_unlock();
        }
    }
}

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 17, 0)
static void qi_compute_xperms_replace(u32 ssid, u32 tsid, u16 orig_tclass, u8 driver, u8 base_perm,
                                      struct extended_perms_decision *xpermd)
{
    if (!qi_compute_xperms_shadow(ssid, tsid, orig_tclass, driver, base_perm, xpermd))
        qi_call_orig_xperms(ssid, tsid, orig_tclass, driver, base_perm, xpermd);
}
#else
static void qi_compute_xperms_replace(u32 ssid, u32 tsid, u16 orig_tclass, u8 driver,
                                      struct extended_perms_decision *xpermd)
{
    if (!qi_compute_xperms_shadow(ssid, tsid, orig_tclass, driver, xpermd))
        qi_call_orig_xperms(ssid, tsid, orig_tclass, driver, xpermd);
}
#endif

static int qi_install_decision_hooks(void)
{
    int rc;

    rc = qi_inline_hook_install(&g_hook_compute_av, g_qi_syms.security_compute_av, (void *)qi_compute_av_replace,
                                qi_compute_av_tramp, "security_compute_av");
    if (rc)
        return rc;

    rc = qi_inline_hook_install(&g_hook_compute_av_user, g_qi_syms.security_compute_av_user,
                                (void *)qi_compute_av_user_replace, qi_compute_av_user_tramp,
                                "security_compute_av_user");
    if (rc) {
        qi_inline_hook_remove(&g_hook_compute_av, "security_compute_av");
        return rc;
    }

    rc = qi_inline_hook_install(&g_hook_compute_xperms, g_qi_syms.security_compute_xperms_decision,
                                (void *)qi_compute_xperms_replace, qi_compute_xperms_tramp,
                                "security_compute_xperms_decision");
    if (rc) {
        qi_inline_hook_remove(&g_hook_compute_av_user, "security_compute_av_user");
        qi_inline_hook_remove(&g_hook_compute_av, "security_compute_av");
        return rc;
    }
    return 0;
}

static void qi_remove_decision_hooks(void)
{
    qi_inline_hook_remove(&g_hook_compute_xperms, "security_compute_xperms_decision");
    qi_inline_hook_remove(&g_hook_compute_av_user, "security_compute_av_user");
    qi_inline_hook_remove(&g_hook_compute_av, "security_compute_av");
}

#elif defined(CONFIG_KSU_SE_QI_KPROBE)
/* ---------- Backend B (ARM64 <= 6.1): standard kprobes (zero .text patching) ---------- */

static struct kprobe g_kp_compute_av;
static struct kprobe g_kp_compute_av_user;
static struct kprobe g_kp_compute_xperms;
static bool g_kp_compute_av_ok;
static bool g_kp_compute_av_user_ok;
static bool g_kp_compute_xperms_ok;

/*
 * On arm64, arch/arm64/kernel/probes/kprobes.c calls reset_current_kprobe()
 * and skips single-stepping whenever pre_handler returns non-zero.
 * At function entry (offset 0), x30 (LR) holds the raw unsigned return address
 * and SP is untouched, so clearing BTYPE and jumping to x30 returns cleanly to
 * the caller with zero .text trampoline patching.
 */
static inline void qi_kprobe_return_to_caller(struct pt_regs *regs)
{
#ifdef PSR_BTYPE_MASK
    regs->pstate &= ~PSR_BTYPE_MASK;
#endif
    instruction_pointer_set(regs, regs->regs[30]);
}

static int qi_kp_compute_av(struct kprobe *p, struct pt_regs *regs)
{
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 4, 0)
    u32 ssid = (u32)regs->regs[0];
    u32 tsid = (u32)regs->regs[1];
    u16 orig_tclass = (u16)regs->regs[2];
    struct av_decision *avd = (struct av_decision *)regs->regs[3];
    struct extended_perms *xperms = (struct extended_perms *)regs->regs[4];
#else
    struct selinux_state *state = (struct selinux_state *)regs->regs[0];
    u32 ssid = (u32)regs->regs[1];
    u32 tsid = (u32)regs->regs[2];
    u16 orig_tclass = (u16)regs->regs[3];
    struct av_decision *avd = (struct av_decision *)regs->regs[4];
    struct extended_perms *xperms = (struct extended_perms *)regs->regs[5];

    if (unlikely(state != &selinux_state))
        return 0;
#endif
    if (!qi_compute_av_shadow(ssid, tsid, orig_tclass, avd, xperms))
        return 0;
    qi_kprobe_return_to_caller(regs);
    return 1;
}

static bool qi_compute_av_user_live_norm(u32 ssid, u32 tsid, u16 tclass, struct av_decision *avd)
{
    struct selinux_policy *live_pol;
    struct policydb *lpdb;
    struct sidtab_entry *sentry, *tentry;
    struct context *sctx, *tctx;

    rcu_read_lock();
    live_pol = rcu_dereference(selinux_state.policy);
    if (unlikely(!live_pol || !qi_selinux_initialized() || live_pol != READ_ONCE(g_qi_live_base))) {
        rcu_read_unlock();
        return false;
    }

    avd->allowed = 0;
    avd->auditallow = 0;
    avd->auditdeny = 0xffffffffu;
    avd->seqno = 1u;
    avd->flags = 0;

    lpdb = &live_pol->policydb;

    sentry = qi_call_sidtab_force(live_pol->sidtab, ssid);
    if (unlikely(!sentry))
        goto out;
    if (unlikely(sentry->context.len)) {
        sentry = qi_call_sidtab_force(live_pol->sidtab, SECINITSID_UNLABELED);
        if (unlikely(!sentry))
            goto out;
    }
    sctx = &sentry->context;

    if (ebitmap_get_bit(&lpdb->permissive_map, sctx->type))
        avd->flags |= AVD_FLAGS_PERMISSIVE;

    tentry = qi_call_sidtab_force(live_pol->sidtab, tsid);
    if (unlikely(!tentry))
        goto out;
    if (unlikely(tentry->context.len)) {
        tentry = qi_call_sidtab_force(live_pol->sidtab, SECINITSID_UNLABELED);
        if (unlikely(!tentry))
            goto out;
    }
    tctx = &tentry->context;

    if (unlikely(!tclass)) {
        if (lpdb->allow_unknown)
            avd->allowed = 0xffffffffu;
        goto out;
    }
    if (unlikely(tclass > lpdb->p_classes.nprim))
        goto out;

    qi_call_context_compute_av(lpdb, sctx, tctx, tclass, avd, NULL);

out:
    rcu_read_unlock();
    return true;
}

static int qi_kp_compute_av_user(struct kprobe *p, struct pt_regs *regs)
{
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 4, 0)
    u32 ssid = (u32)regs->regs[0];
    u32 tsid = (u32)regs->regs[1];
    u16 tclass = (u16)regs->regs[2];
    struct av_decision *avd = (struct av_decision *)regs->regs[3];
#else
    struct selinux_state *state = (struct selinux_state *)regs->regs[0];
    u32 ssid = (u32)regs->regs[1];
    u32 tsid = (u32)regs->regs[2];
    u16 tclass = (u16)regs->regs[3];
    struct av_decision *avd = (struct av_decision *)regs->regs[4];

    if (unlikely(state != &selinux_state))
        return 0;
#endif
    if (!qi_compute_av_user_shadow(ssid, tsid, tclass, avd)) {
        if (likely(!READ_ONCE(g_qi_late_seqno_norm)))
            return 0;
        if (!qi_compute_av_user_live_norm(ssid, tsid, tclass, avd))
            return 0;
    }
    qi_kprobe_return_to_caller(regs);
    return 1;
}

static int qi_kp_compute_xperms(struct kprobe *p, struct pt_regs *regs)
{
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 17, 0)
    u32 ssid = (u32)regs->regs[0];
    u32 tsid = (u32)regs->regs[1];
    u16 orig_tclass = (u16)regs->regs[2];
    u8 driver = (u8)regs->regs[3];
    u8 base_perm = (u8)regs->regs[4];
    struct extended_perms_decision *xpermd = (struct extended_perms_decision *)regs->regs[5];

    if (!qi_compute_xperms_shadow(ssid, tsid, orig_tclass, driver, base_perm, xpermd))
        return 0;
#elif LINUX_VERSION_CODE >= KERNEL_VERSION(6, 4, 0)
    u32 ssid = (u32)regs->regs[0];
    u32 tsid = (u32)regs->regs[1];
    u16 orig_tclass = (u16)regs->regs[2];
    u8 driver = (u8)regs->regs[3];
    struct extended_perms_decision *xpermd = (struct extended_perms_decision *)regs->regs[4];

    if (!qi_compute_xperms_shadow(ssid, tsid, orig_tclass, driver, xpermd))
        return 0;
#else
    struct selinux_state *state = (struct selinux_state *)regs->regs[0];
    u32 ssid = (u32)regs->regs[1];
    u32 tsid = (u32)regs->regs[2];
    u16 orig_tclass = (u16)regs->regs[3];
    u8 driver = (u8)regs->regs[4];
    struct extended_perms_decision *xpermd = (struct extended_perms_decision *)regs->regs[5];

    if (unlikely(state != &selinux_state))
        return 0;
    if (!qi_compute_xperms_shadow(ssid, tsid, orig_tclass, driver, xpermd))
        return 0;
#endif
    qi_kprobe_return_to_caller(regs);
    return 1;
}

static int qi_install_one_kprobe(struct kprobe *kp, bool *ok, unsigned long addr, kprobe_pre_handler_t handler,
                                 const char *tag)
{
    int rc;

    if (*ok)
        return 0;
    memset(kp, 0, sizeof(*kp));
    kp->addr = (kprobe_opcode_t *)addr;
    kp->pre_handler = handler;
    rc = register_kprobe(kp);
    if (rc) {
        pr_err("se_qi: register_kprobe(%s @ %px) failed rc=%d\n", tag, (void *)addr, rc);
        return rc;
    }
    *ok = true;
    pr_debug("se_qi: kprobe armed on %s @ %px\n", tag, (void *)addr);
    return 0;
}

static void qi_remove_one_kprobe(struct kprobe *kp, bool *ok)
{
    if (*ok) {
        unregister_kprobe(kp);
        *ok = false;
    }
}

static int qi_install_decision_hooks(void)
{
    int rc;

    rc = qi_install_one_kprobe(&g_kp_compute_av, &g_kp_compute_av_ok, g_qi_syms.security_compute_av, qi_kp_compute_av,
                               "security_compute_av");
    if (rc)
        return rc;

    rc = qi_install_one_kprobe(&g_kp_compute_av_user, &g_kp_compute_av_user_ok, g_qi_syms.security_compute_av_user,
                               qi_kp_compute_av_user, "security_compute_av_user");
    if (rc) {
        qi_remove_one_kprobe(&g_kp_compute_av, &g_kp_compute_av_ok);
        return rc;
    }

    rc =
        qi_install_one_kprobe(&g_kp_compute_xperms, &g_kp_compute_xperms_ok, g_qi_syms.security_compute_xperms_decision,
                              qi_kp_compute_xperms, "security_compute_xperms_decision");
    if (rc) {
        qi_remove_one_kprobe(&g_kp_compute_av_user, &g_kp_compute_av_user_ok);
        qi_remove_one_kprobe(&g_kp_compute_av, &g_kp_compute_av_ok);
        return rc;
    }
    return 0;
}

static void qi_remove_decision_hooks(void)
{
    qi_remove_one_kprobe(&g_kp_compute_xperms, &g_kp_compute_xperms_ok);
    qi_remove_one_kprobe(&g_kp_compute_av_user, &g_kp_compute_av_user_ok);
    qi_remove_one_kprobe(&g_kp_compute_av, &g_kp_compute_av_ok);
}
#else
#error "se_qi requires CONFIG_KSU_SE_QI_INLINE or CONFIG_KSU_SE_QI_KPROBE"
#endif

/* ---------- Hook 3: selinux_inode_setsecurity (vtype via LSM hook) ---------- */

static u16 qi_mode_to_sclass(umode_t mode)
{
    switch (mode & S_IFMT) {
    case S_IFSOCK:
        return SECCLASS_SOCK_FILE;
    case S_IFLNK:
        return SECCLASS_LNK_FILE;
    case S_IFREG:
        return SECCLASS_FILE;
    case S_IFBLK:
        return SECCLASS_BLK_FILE;
    case S_IFDIR:
        return SECCLASS_DIR;
    case S_IFCHR:
        return SECCLASS_CHR_FILE;
    case S_IFIFO:
        return SECCLASS_FIFO_FILE;
    default:
        return SECCLASS_FILE;
    }
}

static bool qi_is_shadow_vtype_ctx(const char *value, size_t size)
{
    char buf[256];
    char *p, *user_s, *role_s, *type_s;
    struct selinux_policy *live_pol, *shadow_pol;
    struct user_datum *ud;
    struct role_datum *rd;
    struct type_datum *st, *lt;
    size_t n;
    bool ok = false;

    if (!value || size < 8 || size >= sizeof(buf))
        return false;
    memcpy(buf, value, size);
    buf[size] = '\0';
    n = size;
    while (n > 0 && buf[n - 1] == '\0')
        n--;
    if (n < 8 || memchr(buf, '\0', n))
        return false;

    p = buf;
    user_s = strsep(&p, ":");
    role_s = strsep(&p, ":");
    type_s = strsep(&p, ":");
    if (!user_s || !role_s || !type_s || !*user_s || !*type_s || strcmp(role_s, "object_r") != 0)
        return false;

    rcu_read_lock();
    shadow_pol = rcu_dereference(g_qi_shadow_pol);
    live_pol = rcu_dereference(selinux_state.policy);
    if (shadow_pol && live_pol) {
        ud = symtab_search(&shadow_pol->policydb.p_users, user_s);
        rd = symtab_search(&shadow_pol->policydb.p_roles, role_s);
        st = symtab_search(&shadow_pol->policydb.p_types, type_s);
        lt = symtab_search(&live_pol->policydb.p_types, type_s);
        if (ud && rd && st && !st->attribute && !lt && (!shadow_pol->policydb.mls_enabled || (p && *p)))
            ok = true;
    }
    rcu_read_unlock();
    return ok;
}

typedef int (*qi_inode_setsec_fn)(struct inode *, const char *, const void *, size_t, int);
static int qi_inode_setsecurity(struct inode *inode, const char *name, const void *value, size_t size, int flags);
static struct ksu_lsm_hook g_lsm_inode_setsecurity =
    KSU_LSM_HOOK_INIT(inode_setsecurity, "selinux_inode_setsecurity", qi_inode_setsecurity, 0);
static bool g_lsm_setsec_ok;

static int __nocfi qi_inode_setsecurity(struct inode *inode, const char *name, const void *value, size_t size,
                                        int flags)
{
    qi_inode_setsec_fn orig = (qi_inode_setsec_fn)g_lsm_inode_setsecurity.original;
    struct inode_security_struct *isec;
    u32 newsid = 0;
    int rc;

    rc = orig(inode, name, value, size, flags);
    if (likely(rc != -EINVAL || !ksu_qi_active()))
        return rc;
    if (!inode || !name || !value || !size || strcmp(name, XATTR_SELINUX_SUFFIX) != 0)
        return rc;
    if (!capable(CAP_MAC_ADMIN))
        return rc;
    if (!qi_is_shadow_vtype_ctx(value, size))
        return rc;
    if (ksu_qi_ctx_to_sid_force(value, (u32)size, &newsid) || !newsid)
        return rc;

    isec = ksu_selinux_inode(inode);
    if (IS_ERR_OR_NULL(isec))
        return rc;

    spin_lock(&isec->lock);
    isec->sclass = qi_mode_to_sclass(inode->i_mode);
    isec->sid = newsid;
    isec->initialized = LABEL_INITIALIZED;
    spin_unlock(&isec->lock);
    return 0;
}

/* ---------- Hook 4: selinux_setprocattr (uid==0 ksu -> su alias) ---------- */

typedef int (*qi_setprocattr_fn)(const char *, void *, size_t);
static int qi_setprocattr(const char *name, void *value, size_t size);
static struct ksu_lsm_hook g_lsm_setprocattr = KSU_LSM_HOOK_INIT(setprocattr, "selinux_setprocattr", qi_setprocattr, 0);
static bool g_lsm_setprocattr_ok;

static bool qi_matches_aliased_ctx(const char *val, size_t size)
{
    char buf[48];
    size_t n = size;

    if (!val || size == 0 || size >= sizeof(buf))
        return false;
    memcpy(buf, val, n);
    while (n > 0 && (buf[n - 1] == '\0' || buf[n - 1] == '\n'))
        n--;
    buf[n] = '\0';
    if (strcmp(buf, KERNEL_SU_CONTEXT) == 0)
        return true;
    return false;
}

static int __nocfi qi_setprocattr(const char *name, void *value, size_t size)
{
    qi_setprocattr_fn orig = (qi_setprocattr_fn)g_lsm_setprocattr.original;

    if (likely(current_uid().val != 0 || !ksu_qi_active()))
        return orig(name, value, size);

    if (qi_matches_aliased_ctx((const char *)value, size)) {
        char su_ctx[] = KSU_QI_SU_CONTEXT;
        int ret = orig(name, su_ctx, sizeof(KSU_QI_SU_CONTEXT) - 1);

        if (ret >= 0)
            return (int)size;
        return ret;
    }
    return orig(name, value, size);
}

/* ---------- Hook 5: /sys/fs/selinux/{load,policy} privileged shield ---------- */

struct qi_policy_load_memory {
    size_t len;
    void *data;
};

static int (*g_orig_open_policy)(struct inode *, struct file *);
static int (*g_orig_release_policy)(struct inode *, struct file *);
static ssize_t (*g_orig_write_load)(struct file *, const char __user *, size_t, loff_t *);
static bool g_fops_policy_open_patched;
static bool g_fops_policy_release_patched;
static bool g_fops_load_patched;
static loff_t g_qi_policy_live_isize;
static bool g_qi_policy_isize_active;

static int __nocfi qi_open_policy(struct inode *inode, struct file *filp)
{
    int rc;

    rc = g_orig_open_policy(inode, filp);
    if (rc || current_uid().val != 0 || !ksu_qi_active())
        return rc;

    if (filp->private_data) {
        struct qi_policy_load_memory *plm = filp->private_data;
        loff_t live_sz = (loff_t)plm->len;
        void *sbuf = NULL;
        size_t slen = 0;

        if (qi_serialize_shadow_policy(&sbuf, &slen) == 0 && sbuf) {
            vfree(plm->data);
            plm->data = sbuf;
            plm->len = slen;
            WRITE_ONCE(g_qi_policy_live_isize, live_sz);
            WRITE_ONCE(g_qi_policy_isize_active, true);
            if (i_size_read(inode) != (loff_t)slen) {
                inode_lock(inode);
                i_size_write(inode, (loff_t)slen);
                inode_unlock(inode);
            }
        }
    }
    return 0;
}

static int __nocfi qi_release_policy(struct inode *inode, struct file *filp)
{
    if (READ_ONCE(g_qi_policy_isize_active)) {
        loff_t live_sz = READ_ONCE(g_qi_policy_live_isize);

        WRITE_ONCE(g_qi_policy_isize_active, false);
        if (inode && i_size_read(inode) != live_sz) {
            inode_lock(inode);
            i_size_write(inode, live_sz);
            inode_unlock(inode);
        }
    }
    return g_orig_release_policy(inode, filp);
}

static ssize_t __nocfi qi_write_load(struct file *file, const char __user *buf, size_t count, loff_t *ppos)
{
    void *data;
    int rc;

    if (likely(current_uid().val >= 10000 || !ksu_qi_active()))
        return g_orig_write_load(file, buf, count, ppos);

    if (g_qi_syms.avc_has_perm) {
        rc = qi_call_avc_has_perm(qi_current_sid(), SECINITSID_SECURITY, SECCLASS_SECURITY, SECURITY__LOAD_POLICY);
        if (rc)
            return rc;
    } else if (!capable(CAP_MAC_ADMIN)) {
        return -EACCES;
    }

    if (*ppos != 0 || count == 0)
        return -EINVAL;
    if (count > 64 * 1024 * 1024)
        return -ENOMEM;

    data = vmalloc(count);
    if (!data)
        return -ENOMEM;
    if (copy_from_user(data, buf, count)) {
        vfree(data);
        return -EFAULT;
    }

    rc = qi_absorb_load_blob(data, count);
    vfree(data);
    if (rc)
        return rc;
    return (ssize_t)count;
}

/* ---------- Install / Remove lifecycle ---------- */

int qi_decision_install_early_lsm(void)
{
    int rc;

    if (!g_lsm_setsec_ok) {
        rc = ksu_lsm_hook(&g_lsm_inode_setsecurity);
        if (rc)
            pr_warn("se_qi: inode_setsecurity hook failed rc=%d\n", rc);
        else
            g_lsm_setsec_ok = true;
    }
    if (!g_lsm_setprocattr_ok) {
        rc = ksu_lsm_hook(&g_lsm_setprocattr);
        if (rc)
            pr_warn("se_qi: setprocattr hook failed rc=%d\n", rc);
        else
            g_lsm_setprocattr_ok = true;
    }
    return 0;
}

void qi_decision_remove_early_lsm(void)
{
    if (g_lsm_setprocattr_ok) {
        ksu_lsm_unhook(&g_lsm_setprocattr);
        g_lsm_setprocattr_ok = false;
    }
    if (g_lsm_setsec_ok) {
        ksu_lsm_unhook(&g_lsm_inode_setsecurity);
        g_lsm_setsec_ok = false;
    }
}

int qi_decision_install_runtime(void)
{
    int rc;

    rc = qi_install_decision_hooks();
    if (rc)
        return rc;

    if (g_qi_syms.sel_policy_ops && g_qi_syms.sel_open_policy && !g_fops_policy_open_patched) {
        g_orig_open_policy = (int (*)(struct inode *, struct file *))g_qi_syms.sel_open_policy;
        if (qi_patch_ptr_slot((void *)&g_qi_syms.sel_policy_ops->open, (void *)g_qi_syms.sel_open_policy,
                              (void *)qi_open_policy, "sel_policy_ops.open") == 0)
            g_fops_policy_open_patched = true;
    }

    if (g_qi_syms.sel_policy_ops && g_qi_syms.sel_release_policy && !g_fops_policy_release_patched) {
        g_orig_release_policy = (int (*)(struct inode *, struct file *))g_qi_syms.sel_release_policy;
        if (qi_patch_ptr_slot((void *)&g_qi_syms.sel_policy_ops->release, (void *)g_qi_syms.sel_release_policy,
                              (void *)qi_release_policy, "sel_policy_ops.release") == 0)
            g_fops_policy_release_patched = true;
    }

    if (g_qi_syms.sel_load_ops && g_qi_syms.sel_write_load && !g_fops_load_patched) {
        g_orig_write_load = (ssize_t (*)(struct file *, const char __user *, size_t, loff_t *))g_qi_syms.sel_write_load;
        if (qi_patch_ptr_slot((void *)&g_qi_syms.sel_load_ops->write, (void *)g_qi_syms.sel_write_load,
                              (void *)qi_write_load, "sel_load_ops.write") == 0)
            g_fops_load_patched = true;
    }

    return 0;
}

void qi_decision_remove_runtime(void)
{
    if (g_fops_load_patched && g_qi_syms.sel_load_ops && g_orig_write_load) {
        (void)qi_patch_ptr_slot((void *)&g_qi_syms.sel_load_ops->write, (void *)qi_write_load,
                                (void *)g_orig_write_load, "sel_load_ops.write restore");
        g_fops_load_patched = false;
    }
    if (g_fops_policy_release_patched && g_qi_syms.sel_policy_ops && g_orig_release_policy) {
        (void)qi_patch_ptr_slot((void *)&g_qi_syms.sel_policy_ops->release, (void *)qi_release_policy,
                                (void *)g_orig_release_policy, "sel_policy_ops.release restore");
        g_fops_policy_release_patched = false;
    }
    if (g_fops_policy_open_patched && g_qi_syms.sel_policy_ops && g_orig_open_policy) {
        (void)qi_patch_ptr_slot((void *)&g_qi_syms.sel_policy_ops->open, (void *)qi_open_policy,
                                (void *)g_orig_open_policy, "sel_policy_ops.open restore");
        g_fops_policy_open_patched = false;
    }
    qi_remove_decision_hooks();
}
