#include <linux/rcupdate.h>
#include <linux/limits.h>
#include <linux/rculist.h>
#include <linux/mutex.h>
#include <linux/task_work.h>
#include <linux/capability.h>
#include <linux/compiler.h>
#include <linux/fs.h>
#include <linux/gfp.h>
#include <linux/kernel.h>
#include <linux/list.h>
#include <linux/mount.h>
#include <linux/namei.h>
#include <linux/printk.h>
#include <linux/slab.h>
#include <linux/types.h>
#include <linux/version.h>
#include <linux/compiler_types.h>
#include <linux/hashtable.h>
#include <linux/kref.h>

#include "klog.h" // IWYU pragma: keep
#include "ksu.h"
#include "runtime/ksud_boot.h"
#include "selinux/selinux.h"
#include "policy/allowlist.h"
#include "policy/uid_policy.h"
#include "uapi/supercall.h"
#include "manager/manager_identity.h"
#include "infra/su_mount_ns.h"
#include "feature/shell_su_adb_only.h"

#define FILE_MAGIC 0x7f4b5355 // ' KSU', u32
#define FILE_FORMAT_VERSION 4 // u32

#define KSU_APP_PROFILE_PRESERVE_UID 9999 // NOBODY_UID
#define KSU_DEFAULT_SELINUX_DOMAIN "u:r:" KERNEL_SU_DOMAIN ":s0"

// default profiles, these may be used frequently, so we cache it
static struct root_profile default_root_profile;
// This means that we will umount modules by default!
static struct non_root_profile default_non_root_profile = { .umount_modules = true };

static void __init init_default_profiles()
{
    kernel_cap_t full_cap = CAP_FULL_SET;

    default_root_profile.uid = 0;
    default_root_profile.gid = 0;
    default_root_profile.groups_count = 1;
    default_root_profile.groups[0] = 0;
    memcpy(&default_root_profile.capabilities.effective, &full_cap,
           sizeof(default_root_profile.capabilities.effective));
    default_root_profile.namespaces = KSU_NS_INHERITED;
    strcpy(default_root_profile.selinux_domain, KSU_DEFAULT_SELINUX_DOMAIN);

    default_root_profile.flags = 0;
}

struct perm_data {
    struct hlist_node list;
    struct rcu_head rcu;
    struct kref ref;
    struct app_profile profile;
};

// protected by rcu
#define ALLOW_LIST_BITS 8
static DEFINE_HASHTABLE(allow_list, ALLOW_LIST_BITS);
static u16 allow_list_count = 0;

#define KERNEL_SU_ALLOWLIST_NAME ".allowlist"
#define KERNEL_SU_ALLOWLIST_DIR "/data/adb/ksu"
#define KERNEL_SU_ALLOWLIST KERNEL_SU_ALLOWLIST_DIR "/" KERNEL_SU_ALLOWLIST_NAME
#define KERNEL_SU_ALLOWLIST_TMP KERNEL_SU_ALLOWLIST ".tmp"

void ksu_persistent_allow_list(void);

struct app_profile *ksu_get_app_profile(uid_t uid)
{
    struct perm_data *p = NULL;
    bool found;

retry:
    found = false;
    hash_for_each_possible_rcu (allow_list, p, list, uid) {
        if (uid == p->profile.curr_uid) {
            // found it, override it with ours
            found = true;
            break;
        }
    }

    if (!found)
        return NULL;

    if (!kref_get_unless_zero(&p->ref)) {
        goto retry;
    }

    return &p->profile;
}

static inline bool forbid_system_uid(uid_t uid)
{
#define SHELL_UID 2000
#define SYSTEM_UID 1000
    return uid < SHELL_UID && uid != SYSTEM_UID;
}

static bool uid_policy_allow_su(uid_t uid, const struct app_profile *profile)
{
    if (forbid_system_uid(uid))
        return false;

    if (unlikely(is_uid_manager(uid))) {
        // manager is always allowed!
        return true;
    }

    if (unlikely(allow_shell) && uid == SHELL_UID)
        return true;

    return profile && profile->allow_su;
}

static bool uid_policy_should_umount(uid_t uid, const struct app_profile *profile)
{
    if (likely(ksu_is_manager_appid_valid()) && unlikely(ksu_get_manager_appid() == uid % PER_USER_RANGE)) {
        // we should not umount on manager!
        return false;
    }
#ifdef CONFIG_KSU_DISABLE_POLICY
    return !uid_policy_allow_su(uid, profile);
#else
    if (!profile) {
        // no app profile found, it must be non root app
        return READ_ONCE(default_non_root_profile.umount_modules);
    }
    if (profile->allow_su) {
        // if found and it is granted to su, we shouldn't umount for it
        return false;
    }
    // found an app profile
    if (profile->nrp_config.use_default)
        return READ_ONCE(default_non_root_profile.umount_modules);
    return profile->nrp_config.profile.umount_modules;
#endif
}

static bool default_uid_policy_umount(void)
{
#ifdef CONFIG_KSU_DISABLE_POLICY
    return true;
#else
    return READ_ONCE(default_non_root_profile.umount_modules);
#endif
}

static bool uid_policy_equal(const struct app_profile *old, const struct app_profile *new)
{
    uid_t uid = new->curr_uid;

    return uid_policy_allow_su(uid, old) == uid_policy_allow_su(uid, new) &&
           uid_policy_should_umount(uid, old) == uid_policy_should_umount(uid, new);
}

static bool profile_valid(struct app_profile *profile)
{
    if (!profile) {
        return false;
    }

    if (strnlen(profile->key, sizeof(profile->key)) >= sizeof(profile->key)) {
        pr_err("invalid app_profile key\n");
        return false;
    }

    if (profile->version != KSU_APP_PROFILE_VER) {
        pr_info("Unsupported profile version: %d\n", profile->version);
        return false;
    }

    if (profile->allow_su) {
#ifndef CONFIG_KSU_DISABLE_POLICY
        if (profile->rp_config.profile.groups_count > KSU_MAX_GROUPS) {
            pr_err("invalid groups_count in app_profile: %s\n", profile->key);
            return false;
        }

        static const size_t domain_len = sizeof(profile->rp_config.profile.selinux_domain);
        size_t len = strnlen(profile->rp_config.profile.selinux_domain, domain_len);

        if (len == 0 || len >= domain_len) {
            pr_err("invalid selinux_domain in app_profile: %s\n", profile->key);
            return false;
        }
#endif
    }

    return true;
}

static void release_perm_data(struct kref *ref)
{
    struct perm_data *p = container_of(ref, struct perm_data, ref);
    kfree_rcu(p, rcu);
}

static void put_perm_data(struct perm_data *data)
{
    kref_put(&data->ref, release_perm_data);
}

int ksu_set_app_profile(struct app_profile *profile)
{
    struct perm_data *p, *np;
    int result = 0;
    bool changed = false;

    if (!profile_valid(profile)) {
        pr_err("Failed to set app profile: invalid profile!\n");
        return -EINVAL;
    }

#ifdef CONFIG_KSU_DISABLE_POLICY
    if (profile->allow_su) {
        profile->rp_config.use_default = true;
        memset(profile->rp_config.template_name, 0, sizeof(profile->rp_config.template_name));
        memset(&profile->rp_config.profile, 0, sizeof(profile->rp_config.profile));
    } else {
        profile->nrp_config.use_default = true;
        memset(&profile->nrp_config.profile, 0, sizeof(profile->nrp_config.profile));
    }
#endif

    // only allow default non root profile
    if (unlikely(profile->curr_uid == KSU_APP_PROFILE_PRESERVE_UID && strcmp(profile->key, "$") != 0)) {
        return -EINVAL;
    }

    mutex_lock(&ksu_uid_policy_mutex);

    hash_for_each_possible (allow_list, p, list, profile->curr_uid) {
        if (profile->curr_uid == p->profile.curr_uid) {
            if (strcmp(profile->key, p->profile.key) != 0) {
                pr_warn("ksu_set_app_profile: key changed: uid=%d orig=%s new=%s\n", profile->curr_uid, p->profile.key,
                        profile->key);
            }
            // found it, just override it all!
            np = (struct perm_data *)kzalloc(sizeof(struct perm_data), GFP_KERNEL);
            if (!np) {
                result = -ENOMEM;
                goto out_unlock;
            }
            kref_init(&np->ref);
            memcpy(&np->profile, profile, sizeof(*profile));
            changed = profile->curr_uid != KSU_APP_PROFILE_PRESERVE_UID && !uid_policy_equal(&p->profile, profile);
            hlist_replace_rcu(&p->list, &np->list);
            put_perm_data(p);
            goto out;
        }
    }

    if (unlikely(allow_list_count == U16_MAX)) {
        pr_err("too many app profile\n");
        result = -E2BIG;
        goto out_unlock;
    }

    // not found, alloc a new node!
    np = (struct perm_data *)kzalloc(sizeof(struct perm_data), GFP_KERNEL);
    if (!np) {
        pr_err("ksu_set_app_profile alloc failed\n");
        result = -ENOMEM;
        goto out_unlock;
    }

    kref_init(&np->ref);
    memcpy(&np->profile, profile, sizeof(*profile));
    if (profile->allow_su) {
        pr_info("set root profile, key: %s, uid: %d, gid: %d, context: %s\n", profile->key, profile->curr_uid,
                profile->rp_config.profile.gid, profile->rp_config.profile.selinux_domain);
    } else {
        pr_info("set app profile, key: %s, uid: %d, umount modules: %d\n", profile->key, profile->curr_uid,
                profile->nrp_config.profile.umount_modules);
    }

    hash_add_rcu(allow_list, &np->list, np->profile.curr_uid);
    ++allow_list_count;
    changed = profile->curr_uid != KSU_APP_PROFILE_PRESERVE_UID;

out:
    result = 0;

    if (unlikely(profile->curr_uid == KSU_APP_PROFILE_PRESERVE_UID)) {
        // set default non root profile
        bool old_umount = default_uid_policy_umount();

        WRITE_ONCE(default_non_root_profile.umount_modules, profile->nrp_config.profile.umount_modules);
        changed = old_umount != default_uid_policy_umount();
    }

out_unlock:
    if (changed)
        ksu_uid_policy_changed();
    mutex_unlock(&ksu_uid_policy_mutex);
    if (changed)
        ksu_uid_policy_notify();
    return result;
}

bool __ksu_is_allow_uid(uid_t uid)
{
    struct perm_data *p;

    if (forbid_system_uid(uid)) {
        // do not bother going through the list if it's system
        return false;
    }

    if (uid_policy_allow_su(uid, NULL)) {
        return true;
    }

    rcu_read_lock();
    hash_for_each_possible_rcu (allow_list, p, list, uid) {
        if (uid == p->profile.curr_uid && p->profile.allow_su) {
            rcu_read_unlock();
            return true;
        }
    }
    rcu_read_unlock();

    return false;
}

bool ksu_is_uid_granted_root(uid_t uid)
{
    if (unlikely(uid == 0)) {
        // already root, but only allow our domain.
        return is_ksu_domain();
    }
    return __ksu_is_allow_uid(uid);
}

bool __ksu_is_allow_uid_for_current(uid_t uid)
{
    if (unlikely(uid == SHELL_UID) && !ksu_shell_su_allowed_for_current()) {
        return false;
    }
    return ksu_is_uid_granted_root(uid);
}

bool ksu_uid_should_umount(uid_t uid)
{
    if (likely(ksu_is_manager_appid_valid()) && unlikely(ksu_get_manager_appid() == uid % PER_USER_RANGE)) {
        // we should not umount on manager!
        return false;
    }
#ifdef CONFIG_KSU_DISABLE_POLICY
    return !__ksu_is_allow_uid(uid);
#else
    struct app_profile *profile;
    bool res;

    rcu_read_lock();
    profile = ksu_get_app_profile(uid);
    res = uid_policy_should_umount(uid, profile);
    rcu_read_unlock();

    if (profile)
        ksu_put_app_profile(profile);
    return res;
#endif
}

int ksu_get_uid_policy_snapshot(struct ksu_get_uid_policy_snapshot_cmd *cmd, struct ksu_uid_policy *entries)
{
    struct perm_data *p;
    u32 count = 0;
    int bucket;

    mutex_lock(&ksu_uid_policy_mutex);
    hash_for_each (allow_list, bucket, p, list) {
        uid_t uid = p->profile.curr_uid;

        if (uid == KSU_APP_PROFILE_PRESERVE_UID)
            continue;
        if (count < cmd->capacity) {
            entries[count] = (struct ksu_uid_policy){
                .uid = uid,
                .allow_su = uid_policy_allow_su(uid, &p->profile),
                .umount_modules = uid_policy_should_umount(uid, &p->profile),
            };
        }
        count++;
    }
    cmd->generation = ksu_uid_policy_generation();
    cmd->count = count;
    cmd->manager_appid = ksu_get_manager_appid();
    cmd->default_umount_modules = default_uid_policy_umount();
    mutex_unlock(&ksu_uid_policy_mutex);

    return count > cmd->capacity ? -ENOSPC : 0;
}

void ksu_put_app_profile(struct app_profile *profile)
{
    struct perm_data *p = container_of(profile, struct perm_data, profile);
    put_perm_data(p);
}

struct root_profile *ksu_get_root_profile(uid_t uid)
{
#ifdef CONFIG_KSU_DISABLE_POLICY
    (void)uid;
    return &default_root_profile;
#else
    struct perm_data *p = NULL;
    struct root_profile *res;

    rcu_read_lock();
    if (is_uid_manager(uid)) {
        goto use_default;
    }

    if (unlikely(allow_shell && uid == SHELL_UID)) {
        goto use_default;
    }

retry:
    res = NULL;
    hash_for_each_possible_rcu (allow_list, p, list, uid) {
        if (uid == p->profile.curr_uid && p->profile.allow_su) {
            if (!p->profile.rp_config.use_default) {
                if (!kref_get_unless_zero(&p->ref)) {
                    goto retry;
                }
                res = &p->profile.rp_config.profile;
            }
            break;
        }
    }

    if (unlikely(!res)) {
    use_default:
        res = &default_root_profile;
    }

    rcu_read_unlock();
    return res;
#endif
}

void ksu_put_root_profile(struct root_profile *profile)
{
    if (likely(profile == &default_root_profile))
        return;
    struct perm_data *p = container_of(profile, struct perm_data, profile.rp_config.profile);
    put_perm_data(p);
}

bool ksu_get_allow_list(int *array, u16 length, u16 *out_length, u16 *out_total, bool allow)
{
    struct perm_data *p = NULL;
    u16 i = 0, j = 0;
    int iter;
    rcu_read_lock();
    hash_for_each_rcu (allow_list, iter, p, list) {
        if (p->profile.allow_su == allow && !is_uid_manager(p->profile.curr_uid)) {
            if (j < length) {
                array[j++] = p->profile.curr_uid;
            }
            ++i;
        }
    }
    rcu_read_unlock();
    if (out_length) {
        *out_length = j;
    }
    if (out_total) {
        *out_total = i;
    }

    return true;
}

static int write_allow_list(struct file *fp)
{
    u32 magic = FILE_MAGIC;
    u32 version = FILE_FORMAT_VERSION;
    struct perm_data *p = NULL;
    loff_t off = 0;
    int i;

    // store magic and version
    if (kernel_write(fp, &magic, sizeof(magic), &off) != sizeof(magic)) {
        pr_err("save_allow_list write magic failed.\n");
        return -EIO;
    }

    if (kernel_write(fp, &version, sizeof(version), &off) != sizeof(version)) {
        pr_err("save_allow_list write version failed.\n");
        return -EIO;
    }

    mutex_lock(&ksu_uid_policy_mutex);
    hash_for_each (allow_list, i, p, list) {
        if (kernel_write(fp, &p->profile, sizeof(p->profile), &off) != sizeof(p->profile)) {
            mutex_unlock(&ksu_uid_policy_mutex);
            pr_err("save_allow_list write profile failed.\n");
            return -EIO;
        }
    }
    mutex_unlock(&ksu_uid_policy_mutex);

    return vfs_fsync(fp, 0);
}

// Rename the open temp file over the live allowlist. Don't use do_renameat2(): before 5.10.162 it is static and
// takes user pointers.
static int replace_allow_list(struct file *fp)
{
    struct dentry *tmp = fp->f_path.dentry;
    struct dentry *dir = dget_parent(tmp);
    struct dentry *target;
    int ret;

    ret = mnt_want_write(fp->f_path.mnt);
    if (ret)
        goto out_dput_dir;

    inode_lock_nested(d_inode(dir), I_MUTEX_PARENT);
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 16, 0)
    target = lookup_noperm(&QSTR(KERNEL_SU_ALLOWLIST_NAME), dir);
#else
    target = lookup_one_len(KERNEL_SU_ALLOWLIST_NAME, dir, strlen(KERNEL_SU_ALLOWLIST_NAME));
#endif
    if (IS_ERR(target)) {
        ret = PTR_ERR(target);
        goto out_unlock;
    }

    if (d_unhashed(tmp) || tmp->d_parent != dir) {
        ret = -ESTALE;
        goto out_dput;
    }

#if LINUX_VERSION_CODE >= KERNEL_VERSION(5, 12, 0)
    struct renamedata rd = {
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
        .mnt_idmap = &nop_mnt_idmap,
        .old_parent = dir,
        .new_parent = dir,
#else
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 3, 0)
        .old_mnt_idmap = &nop_mnt_idmap,
        .new_mnt_idmap = &nop_mnt_idmap,
#else
        .old_mnt_userns = &init_user_ns,
        .new_mnt_userns = &init_user_ns,
#endif
        .old_dir = d_inode(dir),
        .new_dir = d_inode(dir),
#endif
        .old_dentry = tmp,
        .new_dentry = target,
    };
    ret = vfs_rename(&rd);
#else
    ret = vfs_rename(d_inode(dir), tmp, d_inode(dir), target, NULL, 0);
#endif

out_dput:
    dput(target);
out_unlock:
    inode_unlock(d_inode(dir));
    mnt_drop_write(fp->f_path.mnt);
out_dput_dir:
    dput(dir);
    return ret;
}

// Without this, a crash can bring the old file back after a successful rename
static int sync_allow_list_dir(void)
{
    struct file *dir = filp_open(KERNEL_SU_ALLOWLIST_DIR, O_RDONLY | O_DIRECTORY, 0);
    int ret;

    if (IS_ERR(dir))
        return PTR_ERR(dir);

    ret = vfs_fsync(dir, 0);
    filp_close(dir, 0);
    return ret;
}

// TODO: move to kernel thread or work queue
static void do_persistent_allow_list(struct callback_head *_cb)
{
    int ret;

    const struct cred *saved = override_creds(ksu_cred);
    // Never touch the live file until the new one is complete on disk
    struct file *fp = filp_open(KERNEL_SU_ALLOWLIST_TMP, O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (IS_ERR(fp)) {
        pr_err("save_allow_list create file failed: %ld\n", PTR_ERR(fp));
        goto out;
    }

    ret = write_allow_list(fp);
    if (!ret)
        ret = replace_allow_list(fp);
    filp_close(fp, 0);
    if (ret) {
        pr_err("save_allow_list failed, keep the old file: %d\n", ret);
        goto out;
    }

    ret = sync_allow_list_dir();
    if (ret)
        pr_err("save_allow_list sync dir failed: %d\n", ret);
out:
    revert_creds(saved);
    kfree(_cb);
}

void ksu_persistent_allow_list()
{
    struct task_struct *tsk;

    rcu_read_lock();
    tsk = get_pid_task(find_vpid(1), PIDTYPE_PID);
    if (!tsk) {
        rcu_read_unlock();
        pr_err("save_allow_list find init task err\n");
        return;
    }
    rcu_read_unlock();

    struct callback_head *cb = kzalloc(sizeof(struct callback_head), GFP_KERNEL);
    if (!cb) {
        pr_err("save_allow_list alloc cb err\b");
        goto put_task;
    }
    cb->func = do_persistent_allow_list;
    if (task_work_add(tsk, cb, TWA_RESUME)) {
        kfree(cb);
        pr_warn("save_allow_list add task_work failed\n");
    }

put_task:
    put_task_struct(tsk);
}

static void migrate_profile(u32 version, struct app_profile *profile)
{
    char *domain;
    static const size_t domain_len = sizeof(profile->rp_config.profile.selinux_domain);

    switch (version) {
    case 2:
        if (profile->allow_su) {
            domain = profile->rp_config.profile.selinux_domain;
            if (strncmp(domain, "u:r:su:s0", domain_len) == 0) {
                strscpy_pad(domain, KSU_DEFAULT_SELINUX_DOMAIN, domain_len);
                pr_info("migrated domain of profile: %s\n", profile->key);
            }
        }
        fallthrough;
    case 3:
        if (profile->allow_su) {
            profile->rp_config.profile.flags = FLAG_KSU_NO_NEW_PRIVS;
        }
        break;
    }

    profile->version = KSU_APP_PROFILE_VER;
}

void ksu_load_allow_list()
{
#ifdef CONFIG_KSU_DISABLE_POLICY
    pr_info("allowlist load skipped because policy is disabled\n");
    return;
#endif

    loff_t off = 0;
    ssize_t ret = 0;
    struct file *fp = NULL;
    u32 magic;
    u32 version;
    size_t app_profile_size;

    // load allowlist now!
    fp = filp_open(KERNEL_SU_ALLOWLIST, O_RDONLY, 0);
    if (IS_ERR(fp)) {
        pr_err("load_allow_list open file failed: %ld\n", PTR_ERR(fp));
        return;
    }

    // verify magic
    if (kernel_read(fp, &magic, sizeof(magic), &off) != sizeof(magic) || magic != FILE_MAGIC) {
        pr_err("allowlist file invalid: %d!\n", magic);
        goto exit;
    }

    // get file version
    if (kernel_read(fp, &version, sizeof(version), &off) != sizeof(version)) {
        pr_err("allowlist read version: %d failed\n", version);
        goto exit;
    }

    if (version < 2 || version > KSU_APP_PROFILE_VER) {
        pr_err("invalid allowlist version: %d\n", version);
        goto exit;
    }

    pr_info("allowlist version: %d\n", version);

    static const size_t kAppProfileSizePreV4 = 776;
    app_profile_size = version < KSU_APP_PROFILE_VER ? kAppProfileSizePreV4 : sizeof(struct app_profile);

    while (true) {
        struct app_profile profile;

        ret = kernel_read(fp, &profile, app_profile_size, &off);

        if (ret != app_profile_size) {
            if (ret != 0)
                pr_info("load_allow_list read err: %zd\n", ret);
            break;
        }

        migrate_profile(version, &profile);

        pr_info("load_allow_uid, name: %s, uid: %d, allow: %d\n", profile.key, profile.curr_uid, profile.allow_su);
        ksu_set_app_profile(&profile);
    }
    filp_close(fp, 0);
    if (version < KSU_APP_PROFILE_VER)
        ksu_persistent_allow_list();
    return;

exit:
    filp_close(fp, 0);
}

void ksu_prune_allowlist(bool (*is_uid_valid)(uid_t, char *, void *), void *data)
{
    struct perm_data *np = NULL;
    struct hlist_node *tmp;
    int i;

    if (!ksu_boot_completed) {
        pr_info("boot not completed, skip prune\n");
        return;
    }

    bool modified = false;
    mutex_lock(&ksu_uid_policy_mutex);
    hash_for_each_safe (allow_list, i, tmp, np, list) {
        uid_t uid = np->profile.curr_uid;
        char *package = np->profile.key;
        // we use this uid for special cases, don't prune it!
        bool is_preserved_uid = uid == KSU_APP_PROFILE_PRESERVE_UID || uid == WEBVIEW_ZYGOTE_UID;
        if (!is_preserved_uid && !is_uid_valid(uid, package, data)) {
            modified = true;
            hlist_del_rcu(&np->list);
            put_perm_data(np);
            --allow_list_count;
        }
    }
    if (modified)
        ksu_uid_policy_changed();
    mutex_unlock(&ksu_uid_policy_mutex);

    if (modified) {
        ksu_uid_policy_notify();
        smp_mb();
        ksu_persistent_allow_list();
    }
}

void __init ksu_allowlist_init(void)
{
    init_default_profiles();
}

void __exit ksu_allowlist_exit(void)
{
    struct perm_data *np = NULL;
    struct hlist_node *tmp;
    int i;

    // free allowlist
    mutex_lock(&ksu_uid_policy_mutex);
    hash_for_each_safe (allow_list, i, tmp, np, list) {
        hlist_del(&np->list);
        put_perm_data(np);
    }
    mutex_unlock(&ksu_uid_policy_mutex);
}
