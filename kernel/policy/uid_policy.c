#include <linux/anon_inodes.h>
#include <linux/atomic.h>
#include <linux/err.h>
#include <linux/file.h>
#include <linux/fs.h>
#include <linux/limits.h>
#include <linux/mm.h>
#include <linux/poll.h>
#include <linux/slab.h>
#include <linux/uaccess.h>

#include "policy/allowlist.h"
#include "policy/uid_policy.h"
#include "uapi/supercall.h"

DEFINE_MUTEX(ksu_uid_policy_mutex);
static atomic64_t policy_generation = ATOMIC64_INIT(1);
static DECLARE_WAIT_QUEUE_HEAD(policy_wait);

struct uid_policy_reader {
    struct mutex read_mutex;
    atomic64_t generation;
};

u64 ksu_uid_policy_generation(void)
{
    return atomic64_read(&policy_generation);
}

void ksu_uid_policy_changed(void)
{
    lockdep_assert_held(&ksu_uid_policy_mutex);
    atomic64_inc(&policy_generation);
}

void ksu_uid_policy_notify(void)
{
    wake_up_interruptible_poll(&policy_wait, EPOLLIN | EPOLLRDNORM);
}

int ksu_uid_policy_get_snapshot(void __user *arg)
{
    struct ksu_get_uid_policy_snapshot_cmd cmd;
    struct ksu_uid_policy *entries = NULL;
    u32 capacity;
    int ret;

    if (copy_from_user(&cmd, arg, sizeof(cmd)))
        return -EFAULT;
    if (cmd.reserved[0] || cmd.reserved[1] || cmd.reserved[2])
        return -EINVAL;

    /* The profile table has at most U16_MAX entries. Bound user allocations. */
    capacity = min_t(u32, cmd.capacity, U16_MAX);
    if (capacity) {
        entries = kvmalloc_array(capacity, sizeof(*entries), GFP_KERNEL);
        if (!entries)
            return -ENOMEM;
    }

    ret = ksu_get_uid_policy_snapshot(&cmd, entries);
    if (!ret && cmd.count && copy_to_user(u64_to_user_ptr(cmd.entries), entries, cmd.count * sizeof(*entries)))
        ret = -EFAULT;
    if ((!ret || ret == -ENOSPC) && copy_to_user(arg, &cmd, sizeof(cmd)))
        ret = -EFAULT;

    kvfree(entries);
    return ret;
}

static bool uid_policy_reader_ready(struct uid_policy_reader *reader)
{
    return ksu_uid_policy_generation() != atomic64_read(&reader->generation);
}

static ssize_t uid_policy_read(struct file *file, char __user *buf, size_t count, loff_t *ppos)
{
    struct uid_policy_reader *reader = file->private_data;
    struct ksu_uid_policy_event event;
    int ret;

    if (!count)
        return 0;
    if (count < sizeof(event))
        return -EINVAL;

    if (file->f_flags & O_NONBLOCK) {
        if (!mutex_trylock(&reader->read_mutex))
            return -EAGAIN;
    } else {
        ret = mutex_lock_interruptible(&reader->read_mutex);
        if (ret)
            return ret;
    }

    while (!uid_policy_reader_ready(reader)) {
        if (file->f_flags & O_NONBLOCK) {
            ret = -EAGAIN;
            goto out;
        }
        ret = wait_event_interruptible(policy_wait, uid_policy_reader_ready(reader));
        if (ret)
            goto out;
    }

    event.generation = ksu_uid_policy_generation();
    if (copy_to_user(buf, &event, sizeof(event))) {
        ret = -EFAULT;
        goto out;
    }

    /* A change during copy_to_user must remain visible to the next read. */
    atomic64_set(&reader->generation, event.generation);
    ret = sizeof(event);
out:
    mutex_unlock(&reader->read_mutex);
    return ret;
}

static __poll_t uid_policy_poll(struct file *file, poll_table *wait)
{
    struct uid_policy_reader *reader = file->private_data;

    poll_wait(file, &policy_wait, wait);
    return uid_policy_reader_ready(reader) ? EPOLLIN | EPOLLRDNORM : 0;
}

static int uid_policy_release(struct inode *inode, struct file *file)
{
    kfree(file->private_data);
    return 0;
}

static const struct file_operations uid_policy_fops = {
    .owner = THIS_MODULE,
    .read = uid_policy_read,
    .poll = uid_policy_poll,
    .release = uid_policy_release,
};

int ksu_uid_policy_get_event_fd(void __user *arg)
{
    struct ksu_get_uid_policy_event_fd_cmd cmd;
    struct uid_policy_reader *reader;
    int fd;

    if (copy_from_user(&cmd, arg, sizeof(cmd)))
        return -EFAULT;
    if (cmd.flags || cmd.reserved || cmd.generation > ksu_uid_policy_generation())
        return -EINVAL;

    reader = kzalloc(sizeof(*reader), GFP_KERNEL);
    if (!reader)
        return -ENOMEM;
    mutex_init(&reader->read_mutex);
    atomic64_set(&reader->generation, cmd.generation);

    fd = anon_inode_getfd("[ksu_uid_policy]", &uid_policy_fops, reader, O_RDONLY | O_CLOEXEC);
    if (fd < 0)
        kfree(reader);
    return fd;
}
