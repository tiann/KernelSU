#include "ss/avtab.h"
#include "ss/constraint.h"
#include "ss/ebitmap.h"
#include "ss/hashtab.h"
#include "ss/policydb.h"
#include "ss/services.h"
#include <linux/gfp.h>
#include <linux/printk.h>
#include <linux/rcupdate.h>
#include <linux/seqlock.h>
#include <linux/slab.h>
#include <linux/string.h>
#include <linux/version.h>
#include <linux/vmalloc.h>

#include "sepolicy.h"
#include "klog.h" // IWYU pragma: keep
#include "ss/symtab.h"

#define KSU_SUPPORT_ADD_TYPE

//////////////////////////////////////////////////////
// Declaration
//////////////////////////////////////////////////////

static struct avtab_node *get_avtab_node(struct policydb *db, struct avtab_key *key,
                                         struct avtab_extended_perms *xperms);

static bool is_redundant_avtab_node(struct avtab_node *node);

static bool remove_avtab_node(struct policydb *db, struct avtab_node *node);

static bool add_rule(struct policydb *db, const char *s, const char *t, const char *c, const char *p, int effect,
                     bool invert);

static bool add_rule_raw(struct policydb *db, struct type_datum *src, struct type_datum *tgt, struct class_datum *cls,
                         struct perm_datum *perm, int effect, bool invert);

static void add_xperm_rule_raw(struct policydb *db, struct type_datum *src, struct type_datum *tgt,
                               struct class_datum *cls, uint16_t low, uint16_t high, int effect, bool invert);
static bool add_xperm_rule(struct policydb *db, const char *s, const char *t, const char *c, const char *range,
                           int effect, bool invert);

static bool add_type_rule(struct policydb *db, const char *s, const char *t, const char *c, const char *d, int effect);

static bool add_filename_trans(struct policydb *db, const char *s, const char *t, const char *c, const char *d,
                               const char *o);

static bool add_genfscon(struct policydb *db, const char *fs_name, const char *path, const char *context);

static bool add_type(struct policydb *db, const char *type_name, bool attr);

static bool set_type_state(struct policydb *db, const char *type_name, bool permissive);

static void add_typeattribute_raw(struct policydb *db, struct type_datum *type, struct type_datum *attr);

static bool add_typeattribute(struct policydb *db, const char *type, const char *attr);

static DEFINE_SEQLOCK(ksu_original_types_lock);
static const struct policydb *ksu_original_types_policy;
static const struct policydb *ksu_original_types_backup;
static u32 ksu_original_types_limit;
static u32 ksu_original_types_generation;
static const struct policydb *ksu_incompatible_types_policy;
static u32 ksu_incompatible_types_generation;
static u32 ksu_original_types_watermark;

//////////////////////////////////////////////////////
// Implementation
//////////////////////////////////////////////////////

// Invert is adding rules for auditdeny; in other cases, invert is removing
// rules
#define strip_av(effect, invert) ((effect == AVTAB_AUDITDENY) == !invert)

#define ksu_hash_for_each(node_ptr, n_slot, cur)                                                                       \
    int i;                                                                                                             \
    for (i = 0; i < n_slot; ++i)                                                                                       \
        for (cur = node_ptr[i]; cur; cur = cur->next)

// htable is a struct instead of pointer above 5.8.0:
// https://elixir.bootlin.com/linux/v5.8-rc1/source/security/selinux/ss/symtab.h
#if LINUX_VERSION_CODE >= KERNEL_VERSION(5, 8, 0)
#define ksu_hashtab_for_each(htab, cur) ksu_hash_for_each(htab.htable, htab.size, cur)
#else
#define ksu_hashtab_for_each(htab, cur) ksu_hash_for_each(htab->htable, htab->size, cur)
#endif

// symtab_search is introduced on 5.9.0:
// https://elixir.bootlin.com/linux/v5.9-rc1/source/security/selinux/ss/symtab.h
#if LINUX_VERSION_CODE < KERNEL_VERSION(5, 9, 0)
#define symtab_search(s, name) hashtab_search((s)->table, name)
#define symtab_insert(s, name, datum) hashtab_insert((s)->table, name, datum)
#endif

#define avtab_for_each(avtab, cur) ksu_hash_for_each(avtab.htable, avtab.nslot, cur)

static struct avtab_node *get_avtab_node(struct policydb *db, struct avtab_key *key,
                                         struct avtab_extended_perms *xperms)
{
    struct avtab_node *node;

    /* AVTAB_XPERMS entries are not necessarily unique */
    if (key->specified & AVTAB_XPERMS) {
        bool match = false;
        node = avtab_search_node(&db->te_avtab, key);
        while (node) {
            if ((node->datum.u.xperms->specified == xperms->specified) &&
                (node->datum.u.xperms->driver == xperms->driver)) {
                match = true;
                break;
            }
            node = avtab_search_node_next(node, key->specified);
        }
        if (!match)
            node = NULL;
    } else {
        node = avtab_search_node(&db->te_avtab, key);
    }

    if (!node) {
        struct avtab_datum avdatum = {};
        /*
     * AUDITDENY, aka DONTAUDIT, are &= assigned, versus |= for
     * others. Initialize the data accordingly.
     */
        if (key->specified & AVTAB_XPERMS) {
            avdatum.u.xperms = xperms;
        } else {
            avdatum.u.data = key->specified == AVTAB_AUDITDENY ? ~0U : 0U;
        }
        /* this is used to get the node - insertion is actually unique */
        node = avtab_insert_nonunique(&db->te_avtab, key, &avdatum);
        if (!node)
            return NULL;

        // extra size: add_type() can grow policy without updating db->len
        int grow_size = sizeof(struct avtab_key);
        grow_size += sizeof(struct avtab_datum);
        if (key->specified & AVTAB_XPERMS) {
            grow_size += sizeof(avdatum.u.xperms->specified) + sizeof(avdatum.u.xperms->driver) +
                         sizeof(avdatum.u.xperms->perms.p);
        }
        db->len += grow_size;
    }

    return node;
}

static bool is_redundant_avtab_node(struct avtab_node *node)
{
    if (node->key.specified & AVTAB_XPERMS)
        return node->datum.u.xperms == NULL;
    if (!(node->key.specified & AVTAB_AV))
        return false;
    if (node->key.specified & AVTAB_AUDITDENY)
        return node->datum.u.data == ~0U;
    return node->datum.u.data == 0U;
}

static bool remove_avtab_node(struct policydb *db, struct avtab_node *node)
{
    int i;
    int ret;
    // https://github.com/torvalds/linux/blob/v6.1/security/selinux/ss/avtab.c#L619
    int shrink_size = sizeof(node->key.source_type) + sizeof(node->key.target_type) + sizeof(node->key.target_class) +
                      sizeof(node->key.specified);
    struct avtab removed = {};
    struct avtab_node *n;
    struct avtab_node *prev;

    ret = avtab_alloc(&removed, 1);
    if (ret < 0)
        return false;

    for (i = 0; i < db->te_avtab.nslot; i++) {
        prev = NULL;
        for (n = db->te_avtab.htable[i]; n; prev = n, n = n->next) {
            if (n != node)
                continue;

            if (prev)
                prev->next = n->next;
            else
                db->te_avtab.htable[i] = n->next;

            if (db->te_avtab.nel > 0)
                db->te_avtab.nel--;

            if (n->key.specified & AVTAB_XPERMS)
                // specified and driver are u8, perms.p holds 8 u32s
                shrink_size += sizeof(n->datum.u.xperms->specified) + sizeof(n->datum.u.xperms->driver) +
                               sizeof(n->datum.u.xperms->perms.p);
            else
                // data is u32
                shrink_size += sizeof(n->datum.u.data);
            n->next = NULL;
            removed.htable[0] = n;
            removed.nel = 1;
            avtab_destroy(&removed);
            if (db->len >= shrink_size)
                db->len -= shrink_size;
            return true;
        }
    }

    avtab_destroy(&removed);
    return false;
}

static bool add_rule(struct policydb *db, const char *s, const char *t, const char *c, const char *p, int effect,
                     bool invert)
{
    struct type_datum *src = NULL, *tgt = NULL;
    struct class_datum *cls = NULL;
    struct perm_datum *perm = NULL;

    if (s) {
        src = symtab_search(&db->p_types, s);
        if (src == NULL) {
            pr_info("source type %s does not exist\n", s);
            return false;
        }
    }

    if (t) {
        tgt = symtab_search(&db->p_types, t);
        if (tgt == NULL) {
            pr_info("target type %s does not exist\n", t);
            return false;
        }
    }

    if (c) {
        cls = symtab_search(&db->p_classes, c);
        if (cls == NULL) {
            pr_info("class %s does not exist\n", c);
            return false;
        }
    }

    if (p) {
        if (c == NULL) {
            pr_info("No class is specified, cannot add perm [%s] \n", p);
            return false;
        }

        perm = symtab_search(&cls->permissions, p);
        if (perm == NULL && cls->comdatum != NULL) {
            perm = symtab_search(&cls->comdatum->permissions, p);
        }
        if (perm == NULL) {
            pr_info("perm %s does not exist in class %s\n", p, c);
            return false;
        }
    }
    return add_rule_raw(db, src, tgt, cls, perm, effect, invert);
}

static bool add_rule_raw(struct policydb *db, struct type_datum *src, struct type_datum *tgt, struct class_datum *cls,
                         struct perm_datum *perm, int effect, bool invert)
{
    bool success = true;

    if (src == NULL) {
        struct hashtab_node *node;
        if (strip_av(effect, invert)) {
            ksu_hashtab_for_each(db->p_types.table, node)
            {
                success &= add_rule_raw(db, (struct type_datum *)node->datum, tgt, cls, perm, effect, invert);
            };
        } else {
            ksu_hashtab_for_each(db->p_types.table, node)
            {
                struct type_datum *type = (struct type_datum *)(node->datum);
                if (type->attribute) {
                    success &= add_rule_raw(db, type, tgt, cls, perm, effect, invert);
                }
            };
        }
    } else if (tgt == NULL) {
        struct hashtab_node *node;
        if (strip_av(effect, invert)) {
            ksu_hashtab_for_each(db->p_types.table, node)
            {
                success &= add_rule_raw(db, src, (struct type_datum *)node->datum, cls, perm, effect, invert);
            };
        } else {
            ksu_hashtab_for_each(db->p_types.table, node)
            {
                struct type_datum *type = (struct type_datum *)(node->datum);
                if (type->attribute) {
                    success &= add_rule_raw(db, src, type, cls, perm, effect, invert);
                }
            };
        }
    } else if (cls == NULL) {
        struct hashtab_node *node;
        ksu_hashtab_for_each(db->p_classes.table, node)
        {
            success &= add_rule_raw(db, src, tgt, (struct class_datum *)node->datum, perm, effect, invert);
        }
    } else {
        struct avtab_key key;
        struct avtab_node *node;

        key.source_type = src->value;
        key.target_type = tgt->value;
        key.target_class = cls->value;
        key.specified = effect;

        if (invert && effect != AVTAB_AUDITDENY) {
            node = avtab_search_node(&db->te_avtab, &key);
            if (!node)
                return true;
        } else {
            node = get_avtab_node(db, &key, NULL);
            if (!node)
                return false;
        }

        if (invert) {
            if (perm)
                node->datum.u.data &= ~(1U << (perm->value - 1));
            else
                node->datum.u.data = 0U;
        } else {
            if (perm)
                node->datum.u.data |= 1U << (perm->value - 1);
            else
                node->datum.u.data = ~0U;
        }
        if (is_redundant_avtab_node(node))
            return remove_avtab_node(db, node);
    }

    return success;
}

#define ioctl_driver(x) (x >> 8 & 0xFF)
#define ioctl_func(x) (x & 0xFF)

#define xperm_test(x, p) (1 & (p[x >> 5] >> (x & 0x1f)))
#define xperm_set(x, p) (p[x >> 5] |= (1 << (x & 0x1f)))
#define xperm_clear(x, p) (p[x >> 5] &= ~(1 << (x & 0x1f)))

static void add_xperm_rule_raw(struct policydb *db, struct type_datum *src, struct type_datum *tgt,
                               struct class_datum *cls, uint16_t low, uint16_t high, int effect, bool invert)
{
    if (src == NULL) {
        struct hashtab_node *node;
        ksu_hashtab_for_each(db->p_types.table, node)
        {
            struct type_datum *type = (struct type_datum *)(node->datum);
            if (type->attribute) {
                add_xperm_rule_raw(db, type, tgt, cls, low, high, effect, invert);
            }
        };
    } else if (tgt == NULL) {
        struct hashtab_node *node;
        ksu_hashtab_for_each(db->p_types.table, node)
        {
            struct type_datum *type = (struct type_datum *)(node->datum);
            if (type->attribute) {
                add_xperm_rule_raw(db, src, type, cls, low, high, effect, invert);
            }
        };
    } else if (cls == NULL) {
        struct hashtab_node *node;
        ksu_hashtab_for_each(db->p_classes.table, node)
        {
            add_xperm_rule_raw(db, src, tgt, (struct class_datum *)(node->datum), low, high, effect, invert);
        };
    } else {
        struct avtab_key key;
        key.source_type = src->value;
        key.target_type = tgt->value;
        key.target_class = cls->value;
        key.specified = effect;

        struct avtab_datum *datum;
        struct avtab_node *node;
        struct avtab_extended_perms xperms;

        memset(&xperms, 0, sizeof(xperms));
        if (ioctl_driver(low) != ioctl_driver(high)) {
            xperms.specified = AVTAB_XPERMS_IOCTLDRIVER;
            xperms.driver = 0;
        } else {
            xperms.specified = AVTAB_XPERMS_IOCTLFUNCTION;
            xperms.driver = ioctl_driver(low);
        }
        int i;
        if (xperms.specified == AVTAB_XPERMS_IOCTLDRIVER) {
            for (i = ioctl_driver(low); i <= ioctl_driver(high); ++i) {
                if (invert)
                    xperm_clear(i, xperms.perms.p);
                else
                    xperm_set(i, xperms.perms.p);
            }
        } else {
            for (i = ioctl_func(low); i <= ioctl_func(high); ++i) {
                if (invert)
                    xperm_clear(i, xperms.perms.p);
                else
                    xperm_set(i, xperms.perms.p);
            }
        }

        node = get_avtab_node(db, &key, &xperms);
        if (!node) {
            pr_warn("add_xperm_rule_raw cannot found node!\n");
            return;
        }
        datum = &node->datum;

        // Allow updating permission bits of existing xperms
        for (i = 0; i < ARRAY_SIZE(xperms.perms.p); i++)
            datum->u.xperms->perms.p[i] |= xperms.perms.p[i];
    }
}

static bool add_xperm_rule(struct policydb *db, const char *s, const char *t, const char *c, const char *range,
                           int effect, bool invert)
{
    struct type_datum *src = NULL, *tgt = NULL;
    struct class_datum *cls = NULL;

    if (s) {
        src = symtab_search(&db->p_types, s);
        if (src == NULL) {
            pr_info("source type %s does not exist\n", s);
            return false;
        }
    }

    if (t) {
        tgt = symtab_search(&db->p_types, t);
        if (tgt == NULL) {
            pr_info("target type %s does not exist\n", t);
            return false;
        }
    }

    if (c) {
        cls = symtab_search(&db->p_classes, c);
        if (cls == NULL) {
            pr_info("class %s does not exist\n", c);
            return false;
        }
    }

    u16 low, high;

    if (range) {
        if (strchr(range, '-')) {
            sscanf(range, "%hx-%hx", &low, &high);
        } else {
            sscanf(range, "%hx", &low);
            high = low;
        }
    } else {
        low = 0;
        high = 0xFFFF;
    }

    add_xperm_rule_raw(db, src, tgt, cls, low, high, effect, invert);
    return true;
}

static bool add_type_rule(struct policydb *db, const char *s, const char *t, const char *c, const char *d, int effect)
{
    struct type_datum *src, *tgt, *def;
    struct class_datum *cls;

    src = symtab_search(&db->p_types, s);
    if (src == NULL) {
        pr_info("source type %s does not exist\n", s);
        return false;
    }
    tgt = symtab_search(&db->p_types, t);
    if (tgt == NULL) {
        pr_info("target type %s does not exist\n", t);
        return false;
    }
    cls = symtab_search(&db->p_classes, c);
    if (cls == NULL) {
        pr_info("class %s does not exist\n", c);
        return false;
    }
    def = symtab_search(&db->p_types, d);
    if (def == NULL) {
        pr_info("default type %s does not exist\n", d);
        return false;
    }

    struct avtab_key key;
    key.source_type = src->value;
    key.target_type = tgt->value;
    key.target_class = cls->value;
    key.specified = effect;

    struct avtab_node *node = get_avtab_node(db, &key, NULL);
    if (!node)
        return false;
    node->datum.u.data = def->value;

    return true;
}

// 5.9.0 : static inline int hashtab_insert(struct hashtab *h, void *key, void
// *datum, struct hashtab_key_params key_params) 5.8.0: int
// hashtab_insert(struct hashtab *h, void *k, void *d);
#if LINUX_VERSION_CODE >= KERNEL_VERSION(5, 9, 0)
static u32 filenametr_hash(const void *k)
{
    const struct filename_trans_key *ft = k;
    unsigned long hash;
    unsigned int byte_num;
    unsigned char focus;

    hash = ft->ttype ^ ft->tclass;

    byte_num = 0;
    while ((focus = ft->name[byte_num++]))
        hash = partial_name_hash(focus, hash);
    return hash;
}

static int filenametr_cmp(const void *k1, const void *k2)
{
    const struct filename_trans_key *ft1 = k1;
    const struct filename_trans_key *ft2 = k2;
    int v;

    v = ft1->ttype - ft2->ttype;
    if (v)
        return v;

    v = ft1->tclass - ft2->tclass;
    if (v)
        return v;

    return strcmp(ft1->name, ft2->name);
}

static const struct hashtab_key_params filenametr_key_params = {
    .hash = filenametr_hash,
    .cmp = filenametr_cmp,
};
#endif

static bool add_filename_trans(struct policydb *db, const char *s, const char *t, const char *c, const char *d,
                               const char *o)
{
    struct type_datum *src, *tgt, *def;
    struct class_datum *cls;
    struct filename_trans_key *new_key = NULL;
    int rc;

    src = symtab_search(&db->p_types, s);
    if (src == NULL) {
        pr_warn("source type %s does not exist\n", s);
        return false;
    }
    tgt = symtab_search(&db->p_types, t);
    if (tgt == NULL) {
        pr_warn("target type %s does not exist\n", t);
        return false;
    }
    cls = symtab_search(&db->p_classes, c);
    if (cls == NULL) {
        pr_warn("class %s does not exist\n", c);
        return false;
    }
    def = symtab_search(&db->p_types, d);
    if (def == NULL) {
        pr_warn("default type %s does not exist\n", d);
        return false;
    }

    struct filename_trans_key key;
    key.ttype = tgt->value;
    key.tclass = cls->value;
    key.name = (char *)o;

    struct filename_trans_datum *last = NULL;

    struct filename_trans_datum *trans = policydb_filenametr_search(db, &key);
    while (trans) {
        if (ebitmap_get_bit(&trans->stypes, src->value - 1)) {
            // Duplicate, overwrite existing data and return
            trans->otype = def->value;
            return true;
        }
        if (trans->otype == def->value)
            break;
        last = trans;
        trans = trans->next;
    }

    if (trans == NULL) {
        trans = (struct filename_trans_datum *)kcalloc(1, sizeof(*trans), GFP_KERNEL);
        if (!trans) {
            pr_err("add_filename_trans: alloc filename_trans_datum failed\n");
            goto out;
        }
        new_key = (struct filename_trans_key *)kzalloc(sizeof(*new_key), GFP_KERNEL);
        if (!new_key) {
            pr_err("add_filename_trans: alloc filename_trans_key failed\n");
            goto free_trans;
        }
        *new_key = key;
        new_key->name = kstrdup(key.name, GFP_KERNEL);
        if (!new_key->name) {
            pr_err("add_filename_trans: kstrdup name failed\n");
            goto free_key;
        }
        trans->next = last;
        trans->otype = def->value;
        rc = hashtab_insert(&db->filename_trans, new_key, trans, filenametr_key_params);
        if (rc) {
            pr_err("add_filename_trans: hashtab_insert failed: %d\n", rc);
            goto free_name;
        }
    }

    db->compat_filename_trans_count++;
    return ebitmap_set_bit(&trans->stypes, src->value - 1, 1) == 0;

free_name:
    kfree(new_key->name);
free_key:
    kfree(new_key);
free_trans:
    kfree(trans);
out:
    return false;
}

static bool add_genfscon(struct policydb *db, const char *fs_name, const char *path, const char *context)
{
    return false;
}

// https://github.com/torvalds/linux/commit/590b9d576caec6b4c46bba49ed36223a399c3fc5#diff-cc9aa90e094e6e0f47bd7300db4f33cf4366b98b55d8753744f31eb69c691016R844-R845
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 12, 0)
#define ksu_kvrealloc(p, new_size, _old_size) kvrealloc(p, new_size, GFP_KERNEL)
// https://github.com/torvalds/linux/commit/de2860f4636256836450c6543be744a50118fc66#diff-fa19cdd9c3369d7f59aa2e8404628109408dbf8e1b568d1157a27328f75b8410R638-R652
#elif LINUX_VERSION_CODE >= KERNEL_VERSION(5, 15, 0)
#define ksu_kvrealloc(p, new_size, old_size) kvrealloc(p, old_size, new_size, GFP_KERNEL)
#else
// https://cs.android.com/android/_/android/kernel/common/+/f5f3e54f811679761c33526e695bd296190faade
// Some 5.10 kernel don't have this backport, so copy one.
void *ksu_kvrealloc_compat(const void *p, size_t oldsize, size_t newsize, gfp_t flags)
{
    void *newp;

    if (oldsize >= newsize)
        return (void *)p;
    newp = kvmalloc(newsize, flags);
    if (!newp)
        return NULL;
    memcpy(newp, p, oldsize);
    kvfree(p);
    return newp;
}
#define ksu_kvrealloc(p, new_size, old_size) ksu_kvrealloc_compat(p, old_size, new_size, GFP_KERNEL)
#endif

static bool add_type(struct policydb *db, const char *type_name, bool attr)
{
    struct type_datum *type = symtab_search(&db->p_types, type_name);
    if (type) {
        pr_warn("Type %s already exists\n", type_name);
        return true;
    }

    u32 value = ++db->p_types.nprim;
    type = (struct type_datum *)kzalloc(sizeof(struct type_datum), GFP_KERNEL);
    if (!type) {
        pr_err("add_type: alloc type_datum failed.\n");
        return false;
    }

    type->primary = 1;
    type->value = value;
    type->attribute = attr;

    char *key = kstrdup(type_name, GFP_KERNEL);
    if (!key) {
        pr_err("add_type: alloc key failed.\n");
        return false;
    }

    if (symtab_insert(&db->p_types, key, type)) {
        pr_err("add_type: insert symtab failed.\n");
        return false;
    }

    struct ebitmap *new_type_attr_map_array =
        ksu_kvrealloc(db->type_attr_map_array, value * sizeof(struct ebitmap), (value - 1) * sizeof(struct ebitmap));

    if (!new_type_attr_map_array) {
        pr_err("add_type: alloc type_attr_map_array failed\n");
        return false;
    }

    struct type_datum **new_type_val_to_struct = ksu_kvrealloc(
        db->type_val_to_struct, sizeof(*db->type_val_to_struct) * value, sizeof(*db->type_val_to_struct) * (value - 1));

    if (!new_type_val_to_struct) {
        pr_err("add_type: alloc type_val_to_struct failed\n");
        return false;
    }

    char **new_val_to_name_types =
        ksu_kvrealloc(db->sym_val_to_name[SYM_TYPES], sizeof(char *) * value, sizeof(char *) * (value - 1));
    if (!new_val_to_name_types) {
        pr_err("add_type: alloc val_to_name failed\n");
        return false;
    }

    db->type_attr_map_array = new_type_attr_map_array;
    ebitmap_init(&db->type_attr_map_array[value - 1]);
    ebitmap_set_bit(&db->type_attr_map_array[value - 1], value - 1, 1);

    db->type_val_to_struct = new_type_val_to_struct;
    db->type_val_to_struct[value - 1] = type;

    db->sym_val_to_name[SYM_TYPES] = new_val_to_name_types;
    db->sym_val_to_name[SYM_TYPES][value - 1] = key;

    int i;
    for (i = 0; i < db->p_roles.nprim; ++i) {
        ebitmap_set_bit(&db->role_val_to_struct[i]->types, value - 1, 1);
    }

    return true;
}

static bool set_type_state(struct policydb *db, const char *type_name, bool permissive)
{
    struct type_datum *type;
    if (type_name == NULL) {
        struct hashtab_node *node;
        ksu_hashtab_for_each(db->p_types.table, node)
        {
            type = (struct type_datum *)(node->datum);
            if (ebitmap_set_bit(&db->permissive_map, type->value, permissive))
                pr_info("Could not set bit in permissive map\n");
        };
    } else {
        type = (struct type_datum *)symtab_search(&db->p_types, type_name);
        if (type == NULL) {
            pr_info("type %s does not exist\n", type_name);
            return false;
        }
        if (ebitmap_set_bit(&db->permissive_map, type->value, permissive)) {
            pr_info("Could not set bit in permissive map\n");
            return false;
        }
    }
    return true;
}

static void add_typeattribute_raw(struct policydb *db, struct type_datum *type, struct type_datum *attr)
{
    struct ebitmap *sattr = &db->type_attr_map_array[type->value - 1];
    ebitmap_set_bit(sattr, attr->value - 1, 1);

    struct hashtab_node *node;
    struct constraint_node *n;
    struct constraint_expr *e;
    ksu_hashtab_for_each(db->p_classes.table, node)
    {
        struct class_datum *cls = (struct class_datum *)(node->datum);
        for (n = cls->constraints; n; n = n->next) {
            for (e = n->expr; e; e = e->next) {
                if (e->expr_type == CEXPR_NAMES && ebitmap_get_bit(&e->type_names->types, attr->value - 1)) {
                    ebitmap_set_bit(&e->names, type->value - 1, 1);
                }
            }
        }
    };
}

static bool add_typeattribute(struct policydb *db, const char *type, const char *attr)
{
    struct type_datum *type_d = symtab_search(&db->p_types, type);
    if (type_d == NULL) {
        pr_info("type %s does not exist\n", type);
        return false;
    } else if (type_d->attribute) {
        pr_info("type %s is an attribute\n", attr);
        return false;
    }

    struct type_datum *attr_d = symtab_search(&db->p_types, attr);
    if (attr_d == NULL) {
        pr_info("attribute %s does not exist\n", type);
        return false;
    } else if (!attr_d->attribute) {
        pr_info("type %s is not an attribute \n", attr);
        return false;
    }

    add_typeattribute_raw(db, type_d, attr_d);
    return true;
}

//////////////////////////////////////////////////////////////////////////

// Operation on types
bool ksu_type(struct policydb *db, const char *name, const char *attr)
{
    return add_type(db, name, false) && add_typeattribute(db, name, attr);
}

bool ksu_attribute(struct policydb *db, const char *name)
{
    return add_type(db, name, true);
}

bool ksu_permissive(struct policydb *db, const char *type)
{
    return set_type_state(db, type, true);
}

bool ksu_enforce(struct policydb *db, const char *type)
{
    return set_type_state(db, type, false);
}

bool ksu_typeattribute(struct policydb *db, const char *type, const char *attr)
{
    return add_typeattribute(db, type, attr);
}

bool ksu_exists(struct policydb *db, const char *type)
{
    return symtab_search(&db->p_types, type) != NULL;
}

static void invalidate_original_types_locked(void)
{
    WRITE_ONCE(ksu_original_types_policy, NULL);
    WRITE_ONCE(ksu_original_types_limit, 0);
    WRITE_ONCE(ksu_original_types_generation, 0);
    WRITE_ONCE(ksu_incompatible_types_policy, NULL);
    WRITE_ONCE(ksu_incompatible_types_generation, 0);
}

bool ksu_set_original_types(struct policydb *db, struct policydb *orig_db, u32 policy_generation)
{
    unsigned long flags;
    bool valid =
        db && orig_db && policy_generation && orig_db->p_types.nprim && orig_db->p_types.nprim <= db->p_types.nprim;

    write_seqlock_irqsave(&ksu_original_types_lock, flags);
    if (valid) {
        WRITE_ONCE(ksu_original_types_policy, db);
        WRITE_ONCE(ksu_original_types_backup, orig_db);
        WRITE_ONCE(ksu_original_types_limit, orig_db->p_types.nprim);
        WRITE_ONCE(ksu_original_types_generation, policy_generation);
        WRITE_ONCE(ksu_incompatible_types_policy, NULL);
        WRITE_ONCE(ksu_incompatible_types_generation, 0);
        WRITE_ONCE(ksu_original_types_watermark, policy_generation);
    } else if (!db && orig_db && !policy_generation) {
        if (ksu_original_types_backup == orig_db)
            WRITE_ONCE(ksu_original_types_backup, NULL);
    } else {
        invalidate_original_types_locked();
        WRITE_ONCE(ksu_original_types_backup, NULL);
        WRITE_ONCE(ksu_original_types_watermark, 0);
    }
    write_sequnlock_irqrestore(&ksu_original_types_lock, flags);
    return valid;
}

static bool sym_prefix_names_match(const struct policydb *db, const struct policydb *orig_db, unsigned int sym_num,
                                   u32 count)
{
    char *const *live_names = db->sym_val_to_name[sym_num];
    char *const *orig_names = orig_db->sym_val_to_name[sym_num];
    u32 i;

    if (!count)
        return true;
    if (!live_names || !orig_names)
        return false;
    for (i = 0; i < count; i++) {
        if (!live_names[i] || !orig_names[i]) {
            if (live_names[i] != orig_names[i])
                return false;
            continue;
        }
        if (strcmp(live_names[i], orig_names[i]) != 0)
            return false;
    }
    return true;
}

static bool ebitmap_prefix_matches(const struct ebitmap *a, const struct ebitmap *b, u32 limit)
{
    const struct ebitmap_node *na = a->node;
    const struct ebitmap_node *nb = b->node;

    while ((na && na->startbit < limit) || (nb && nb->startbit < limit)) {
        const unsigned long *ma = NULL;
        const unsigned long *mb = NULL;
        unsigned int u;
        u32 start;

        if (na && (!nb || na->startbit < nb->startbit)) {
            start = na->startbit;
            ma = na->maps;
            na = na->next;
        } else if (nb && (!na || nb->startbit < na->startbit)) {
            start = nb->startbit;
            mb = nb->maps;
            nb = nb->next;
        } else {
            start = na->startbit;
            ma = na->maps;
            mb = nb->maps;
            na = na->next;
            nb = nb->next;
        }

        for (u = 0; u < EBITMAP_UNIT_NUMS; u++) {
            u32 bit_base = start + u * EBITMAP_UNIT_SIZE;
            unsigned long wa = ma ? ma[u] : 0;
            unsigned long wb = mb ? mb[u] : 0;
            unsigned long mask = ~0UL;

            if (bit_base >= limit)
                break;
            if (limit - bit_base < EBITMAP_UNIT_SIZE)
                mask = (1UL << (limit - bit_base)) - 1;
            if ((wa ^ wb) & mask)
                return false;
        }
    }
    return true;
}

// https://github.com/torvalds/linux/commit/749153636643aaa793f14e84e864fdaf5ed0620d
// clang-format off
#define ksu_level_datum_level(lev)                                                                                     \
    _Generic((lev)->level, struct mls_level *: (lev)->level, struct mls_level: &(lev)->level)
// clang-format on

static bool mls_level_matches(const struct mls_level *a, const struct mls_level *b, u32 ncats)
{
    return a->sens == b->sens && ebitmap_prefix_matches(&a->cat, &b->cat, ncats);
}

static bool policydb_original_prefix_matches(struct policydb *db, struct policydb *orig_db)
{
    u32 orig_users, orig_roles, orig_types, i;

    if (!db || !orig_db)
        return false;
    orig_users = orig_db->p_users.nprim;
    orig_roles = orig_db->p_roles.nprim;
    orig_types = orig_db->p_types.nprim;
    if (!orig_types || db->mls_enabled != orig_db->mls_enabled || db->p_users.nprim < orig_users ||
        db->p_roles.nprim < orig_roles || db->p_types.nprim < orig_types)
        return false;
    if (orig_db->mls_enabled &&
        (db->p_levels.nprim != orig_db->p_levels.nprim || db->p_cats.nprim != orig_db->p_cats.nprim))
        return false;

    if (!sym_prefix_names_match(db, orig_db, SYM_USERS, orig_users) ||
        !sym_prefix_names_match(db, orig_db, SYM_ROLES, orig_roles) ||
        !sym_prefix_names_match(db, orig_db, SYM_TYPES, orig_types))
        return false;
    if (orig_db->mls_enabled && (!sym_prefix_names_match(db, orig_db, SYM_LEVELS, orig_db->p_levels.nprim) ||
                                 !sym_prefix_names_match(db, orig_db, SYM_CATS, orig_db->p_cats.nprim)))
        return false;

    if (orig_db->mls_enabled) {
        for (i = 0; i < orig_db->p_levels.nprim; i++) {
            const char *name = sym_name(orig_db, SYM_LEVELS, i);
            const struct mls_level *ll_mls, *ol_mls;
            const struct level_datum *ll, *ol;

            if (!name)
                continue;
            ll = symtab_search(&db->p_levels, name);
            ol = symtab_search(&orig_db->p_levels, name);
            if (!ll || !ol || ll->isalias != ol->isalias)
                return false;
            ll_mls = ksu_level_datum_level(ll);
            ol_mls = ksu_level_datum_level(ol);
            if (!ll_mls || !ol_mls || !mls_level_matches(ll_mls, ol_mls, orig_db->p_cats.nprim))
                return false;
        }
    }

    if (!db->type_val_to_struct || !orig_db->type_val_to_struct)
        return false;
    for (i = 0; i < orig_types; i++) {
        const struct type_datum *lt = db->type_val_to_struct[i];
        const struct type_datum *ot = orig_db->type_val_to_struct[i];

        if (!lt || !ot) {
            if (lt != ot)
                return false;
            continue;
        }
        if (lt->value != ot->value || lt->attribute != ot->attribute || lt->primary != ot->primary)
            return false;
    }

    if (orig_roles && (!db->role_val_to_struct || !orig_db->role_val_to_struct))
        return false;
    for (i = 0; i < orig_roles; i++) {
        const struct role_datum *lr = db->role_val_to_struct[i];
        const struct role_datum *orole = orig_db->role_val_to_struct[i];

        if (!lr || !orole) {
            if (lr != orole)
                return false;
            continue;
        }
        if (lr->value != orole->value)
            return false;
        if (orole->value != OBJECT_R_VAL && !ebitmap_prefix_matches(&orole->types, &lr->types, orig_types))
            return false;
    }

    if (orig_users && (!db->user_val_to_struct || !orig_db->user_val_to_struct))
        return false;
    for (i = 0; i < orig_users; i++) {
        const struct user_datum *lu = db->user_val_to_struct[i];
        const struct user_datum *ou = orig_db->user_val_to_struct[i];

        if (!lu || !ou) {
            if (lu != ou)
                return false;
            continue;
        }
        if (lu->value != ou->value || !ebitmap_prefix_matches(&ou->roles, &lu->roles, orig_roles))
            return false;
        if (orig_db->mls_enabled &&
            (!mls_level_matches(&lu->range.level[0], &ou->range.level[0], orig_db->p_cats.nprim) ||
             !mls_level_matches(&lu->range.level[1], &ou->range.level[1], orig_db->p_cats.nprim)))
            return false;
    }

    return true;
}

static bool reconcile_original_types(struct policydb *db, u32 policy_generation, u32 *limit_out)
{
    const struct policydb *policy, *incompat_policy;
    u32 limit, generation, incompat_gen, watermark;
    struct policydb *orig_db;
    unsigned long flags;
    unsigned int seq;
    bool matched;

    if (!db || !policy_generation)
        return false;

    rcu_read_lock();
    do {
        seq = read_seqbegin(&ksu_original_types_lock);
        policy = READ_ONCE(ksu_original_types_policy);
        orig_db = (struct policydb *)READ_ONCE(ksu_original_types_backup);
        limit = READ_ONCE(ksu_original_types_limit);
        generation = READ_ONCE(ksu_original_types_generation);
        incompat_policy = READ_ONCE(ksu_incompatible_types_policy);
        incompat_gen = READ_ONCE(ksu_incompatible_types_generation);
        watermark = READ_ONCE(ksu_original_types_watermark);
    } while (read_seqretry(&ksu_original_types_lock, seq));

    if (!orig_db || !orig_db->p_types.nprim) {
        rcu_read_unlock();
        return false;
    }
    if (policy == db && generation == policy_generation && limit == orig_db->p_types.nprim) {
        if (limit_out)
            *limit_out = limit;
        rcu_read_unlock();
        return true;
    }
    if ((incompat_policy == db && incompat_gen == policy_generation) || (watermark && policy_generation < watermark)) {
        rcu_read_unlock();
        return false;
    }

    matched = policydb_original_prefix_matches(db, orig_db);
    limit = orig_db->p_types.nprim;

    write_seqlock_irqsave(&ksu_original_types_lock, flags);
    if (ksu_original_types_backup == orig_db &&
        (!ksu_original_types_watermark || policy_generation >= ksu_original_types_watermark)) {
        if (policy_generation > ksu_original_types_watermark)
            WRITE_ONCE(ksu_original_types_watermark, policy_generation);
        if (matched) {
            if (ksu_original_types_policy != db || ksu_original_types_limit != limit ||
                ksu_original_types_generation != policy_generation) {
                WRITE_ONCE(ksu_original_types_policy, db);
                WRITE_ONCE(ksu_original_types_limit, limit);
                WRITE_ONCE(ksu_original_types_generation, policy_generation);
                WRITE_ONCE(ksu_incompatible_types_policy, NULL);
                WRITE_ONCE(ksu_incompatible_types_generation, 0);
            }
        } else if (ksu_incompatible_types_policy != db || ksu_incompatible_types_generation != policy_generation) {
            invalidate_original_types_locked();
            WRITE_ONCE(ksu_incompatible_types_policy, db);
            WRITE_ONCE(ksu_incompatible_types_generation, policy_generation);
        }
    } else if (ksu_original_types_backup != orig_db) {
        matched = false;
    }
    write_sequnlock_irqrestore(&ksu_original_types_lock, flags);
    rcu_read_unlock();

    if (matched && limit_out)
        *limit_out = limit;
    return matched;
}

bool ksu_advance_original_types(struct policydb *db, struct policydb *old_db, u32 old_policy_generation,
                                u32 policy_generation)
{
    unsigned long flags;
    bool can_reconcile;
    bool valid;

    write_seqlock_irqsave(&ksu_original_types_lock, flags);
    valid = db && old_db && old_policy_generation && policy_generation && policy_generation > old_policy_generation &&
            policy_generation >= ksu_original_types_watermark && ksu_original_types_limit &&
            ksu_original_types_generation && old_policy_generation == ksu_original_types_generation &&
            ksu_original_types_policy == old_db && db->p_types.nprim >= ksu_original_types_limit;
    if (valid) {
        WRITE_ONCE(ksu_original_types_policy, db);
        WRITE_ONCE(ksu_original_types_generation, policy_generation);
        WRITE_ONCE(ksu_incompatible_types_policy, NULL);
        WRITE_ONCE(ksu_incompatible_types_generation, 0);
        if (policy_generation > ksu_original_types_watermark)
            WRITE_ONCE(ksu_original_types_watermark, policy_generation);
    } else {
        if (old_db && old_policy_generation && old_policy_generation > ksu_original_types_watermark)
            WRITE_ONCE(ksu_original_types_watermark, old_policy_generation);
        invalidate_original_types_locked();
    }
    can_reconcile = !valid && db && old_db && old_policy_generation && policy_generation &&
                    policy_generation > old_policy_generation && policy_generation >= ksu_original_types_watermark &&
                    ksu_original_types_backup;
    write_sequnlock_irqrestore(&ksu_original_types_lock, flags);

    if (can_reconcile)
        return reconcile_original_types(db, policy_generation, NULL);
    return valid;
}

int ksu_type_is_original(struct policydb *db, u32 policy_generation, u32 type_value)
{
    const struct policydb *policy, *backup, *incompat_policy;
    u32 limit, generation, incompat_gen, watermark;
    unsigned int seq;

    if (!db || !policy_generation || type_value > db->p_types.nprim)
        return -1;

    do {
        seq = read_seqbegin(&ksu_original_types_lock);
        policy = READ_ONCE(ksu_original_types_policy);
        backup = READ_ONCE(ksu_original_types_backup);
        limit = READ_ONCE(ksu_original_types_limit);
        generation = READ_ONCE(ksu_original_types_generation);
        incompat_policy = READ_ONCE(ksu_incompatible_types_policy);
        incompat_gen = READ_ONCE(ksu_incompatible_types_generation);
        watermark = READ_ONCE(ksu_original_types_watermark);
    } while (read_seqretry(&ksu_original_types_lock, seq));

    if (likely(policy == db && generation == policy_generation && limit))
        return type_value && type_value <= limit ? 1 : 0;

    if (!backup || (incompat_policy == db && incompat_gen == policy_generation) ||
        (watermark && policy_generation < watermark))
        return -1;

    if (!reconcile_original_types(db, policy_generation, &limit))
        return -1;
    return type_value && type_value <= limit ? 1 : 0;
}

static void forget_original_types(struct policydb *db)
{
    unsigned long flags;

    write_seqlock_irqsave(&ksu_original_types_lock, flags);
    if (ksu_original_types_backup == db)
        WRITE_ONCE(ksu_original_types_backup, NULL);
    if (ksu_original_types_policy == db) {
        WRITE_ONCE(ksu_original_types_policy, NULL);
        WRITE_ONCE(ksu_original_types_limit, 0);
        WRITE_ONCE(ksu_original_types_generation, 0);
    }
    if (ksu_incompatible_types_policy == db) {
        WRITE_ONCE(ksu_incompatible_types_policy, NULL);
        WRITE_ONCE(ksu_incompatible_types_generation, 0);
    }
    write_sequnlock_irqrestore(&ksu_original_types_lock, flags);
}

// Access vector rules
bool ksu_allow(struct policydb *db, const char *src, const char *tgt, const char *cls, const char *perm)
{
    return add_rule(db, src, tgt, cls, perm, AVTAB_ALLOWED, false);
}

bool ksu_deny(struct policydb *db, const char *src, const char *tgt, const char *cls, const char *perm)
{
    return add_rule(db, src, tgt, cls, perm, AVTAB_ALLOWED, true);
}

bool ksu_auditallow(struct policydb *db, const char *src, const char *tgt, const char *cls, const char *perm)
{
    return add_rule(db, src, tgt, cls, perm, AVTAB_AUDITALLOW, false);
}
bool ksu_dontaudit(struct policydb *db, const char *src, const char *tgt, const char *cls, const char *perm)
{
    return add_rule(db, src, tgt, cls, perm, AVTAB_AUDITDENY, true);
}

// Extended permissions access vector rules
bool ksu_allowxperm(struct policydb *db, const char *src, const char *tgt, const char *cls, const char *range)
{
    return add_xperm_rule(db, src, tgt, cls, range, AVTAB_XPERMS_ALLOWED, false);
}

bool ksu_auditallowxperm(struct policydb *db, const char *src, const char *tgt, const char *cls, const char *range)
{
    return add_xperm_rule(db, src, tgt, cls, range, AVTAB_XPERMS_AUDITALLOW, false);
}

bool ksu_dontauditxperm(struct policydb *db, const char *src, const char *tgt, const char *cls, const char *range)
{
    return add_xperm_rule(db, src, tgt, cls, range, AVTAB_XPERMS_DONTAUDIT, false);
}

// Type rules
bool ksu_type_transition(struct policydb *db, const char *src, const char *tgt, const char *cls, const char *def,
                         const char *obj)
{
    if (obj) {
        return add_filename_trans(db, src, tgt, cls, def, obj);
    } else {
        return add_type_rule(db, src, tgt, cls, def, AVTAB_TRANSITION);
    }
}

bool ksu_type_change(struct policydb *db, const char *src, const char *tgt, const char *cls, const char *def)
{
    return add_type_rule(db, src, tgt, cls, def, AVTAB_CHANGE);
}

bool ksu_type_member(struct policydb *db, const char *src, const char *tgt, const char *cls, const char *def)
{
    return add_type_rule(db, src, tgt, cls, def, AVTAB_MEMBER);
}

// File system labeling
bool ksu_genfscon(struct policydb *db, const char *fs_name, const char *path, const char *ctx)
{
    return add_genfscon(db, fs_name, path, ctx);
}

// ======== sepolicy ========

void ksu_destroy_sepolicy(struct selinux_policy *pol)
{
    if (!pol)
        return;
    forget_original_types(&pol->policydb);
    policydb_destroy(&pol->policydb);
    kfree(pol);
}

struct selinux_policy *ksu_dup_sepolicy(struct selinux_policy *old_pol)
{
    int ret;
    size_t len;
    struct selinux_policy *new_pol;
    void *data;
    struct policy_file fp;

    // Some device policy db seems not marking type itself in type_attr_map_array
    // policydb_read() adds each type to its own attribute map, so old_pol->policydb.len may be smaller
    // preserve one ebitmap entry for this condition to avoid trigger -EINVAL
    len = old_pol->policydb.len + (size_t)old_pol->policydb.p_types.nprim * (sizeof(u32) + sizeof(u64));

    data = vmalloc(len);
    if (!data) {
        pr_err("alloc policy buffer len %zu\n", len);
        ret = -ENOMEM;
        goto out_free_data;
    }

    fp.data = data;
    fp.len = len;

    ret = policydb_write(&old_pol->policydb, &fp);
    if (ret) {
        pr_err("sepolicy: policydb_write: %d\n", ret);
        goto out_free_data;
    }
    len -= fp.len;
    // https://android.googlesource.com/kernel/common/+/35a7845718734ae638b85b420534cb859498dab6%5E%21
#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
    // https://android-review.googlesource.com/c/kernel/common/+/3009995/11/security/selinux/ss/policydb.c
    // fixup config
    // 4*2+8+4
    static const size_t kConfigOff = 20;
    if (len >= kConfigOff + sizeof(u32)) {
        u32 *config_ptr = (u32 *)((unsigned long)data + kConfigOff);
        pr_info("old config: %u\n", *config_ptr);
        if (old_pol->policydb.android_netlink_route) {
            pr_info("adding POLICYDB_CONFIG_ANDROID_NETLINK_ROUTE\n");
            *config_ptr |= POLICYDB_CONFIG_ANDROID_NETLINK_ROUTE;
        }
        if (old_pol->policydb.android_netlink_getneigh) {
            pr_info("adding POLICYDB_CONFIG_ANDROID_NETLINK_GETNEIGH\n");
            *config_ptr |= POLICYDB_CONFIG_ANDROID_NETLINK_GETNEIGH;
        }
        pr_info("new config: %u\n", *config_ptr);
    }
#endif
    new_pol = kmemdup(old_pol, sizeof(*old_pol), GFP_KERNEL);
    if (!new_pol) {
        ret = -ENOMEM;
        pr_err("sepolicy: dup old pol\n");
        goto out_free_data;
    }
    memset(&new_pol->policydb, 0, sizeof(new_pol->policydb));

    // rewind fp
    fp.data = data;
    fp.len = len;

    ret = policydb_read(&new_pol->policydb, &fp);
    if (ret) {
        pr_err("sepolicy: policydb_read: %d\n", ret);
        goto out_free_policydb;
    }
    new_pol->policydb.len = len;
    kvfree(data);

    return new_pol;

out_free_policydb:
    kfree(new_pol);

out_free_data:
    kvfree(data);

    return ERR_PTR(ret);
}
