---
description: kprobe অথবা হাতে সোর্স পরিবর্তনের মাধ্যমে non-GKI kernel-এ KernelSU ইন্টিগ্রেট করার আর্কাইভ করা গাইড। KernelSU v1.0-তে non-GKI-এর অফিসিয়াল সাপোর্ট শেষ হয়েছে।
---

# non-GKI ডিভাইসে ইন্টিগ্রেট করা {#integrate-for-non-gki-devices}

::: warning
এই ডকুমেন্টটি শুধু আর্কাইভ হিসেবে রেফারেন্সের জন্য রাখা হয়েছে এবং এটি আর রক্ষণাবেক্ষণ করা হয় না।
KernelSU v1.0 থেকে আমরা non-GKI ডিভাইসের অফিসিয়াল সাপোর্ট বন্ধ করে দিয়েছি।
:::

KernelSU non-GKI kernel-এ ইন্টিগ্রেট করা যায় এবং এটি 4.14 ও তার আগের ভার্সনগুলোতে backport করা হয়েছিল।

non-GKI kernel-গুলো একেকটি একেক রকম (fragmented) হওয়ায় সেগুলো বিল্ড করার কোনো সর্বজনীন উপায় আমাদের কাছে নেই; তাই আমরা non-GKI boot.img দিতে পারি না। তবে আপনি নিজেই KernelSU ইন্টিগ্রেট করা kernel বিল্ড করে নিতে পারেন।

প্রথমত, kernel-এর সোর্স কোড থেকে boot হয় এমন একটি kernel বিল্ড করতে পারা চাই। Kernel যদি open source না হয়, তাহলে আপনার ডিভাইসে KernelSU চালানো কঠিন।

Boot হয় এমন kernel বিল্ড করতে পারলে kernel-এর সোর্স কোডে KernelSU ইন্টিগ্রেট করার দুটি উপায় আছে:

1. `kprobe` দিয়ে স্বয়ংক্রিয়ভাবে
2. ম্যানুয়ালি (হাতে)

## kprobe দিয়ে ইন্টিগ্রেট করা {#integrate-with-kprobe}

KernelSU তার kernel hook-গুলোর জন্য kprobe ব্যবহার করে। আপনার kernel-এ kprobe নির্ভরযোগ্যভাবে চললে আমরা এই উপায়েই KernelSU ইন্টিগ্রেট করার পরামর্শ দিই।

প্রথমে আপনার kernel সোর্স ট্রিতে KernelSU যোগ করুন:

```sh
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s v0.9.5
```

::: info
[KernelSU 1.0 ও তার পরের ভার্সনগুলো আর non-GKI kernel সাপোর্ট করে না](https://github.com/tiann/KernelSU/issues/1705)। সর্বশেষ সাপোর্টেড ভার্সন হলো `v0.9.5`, তাই সঠিক ভার্সনটি ব্যবহার করছেন কি না নিশ্চিত হয়ে নিন।
:::

এরপর দেখে নিন আপনার kernel config-এ kprobe চালু আছে কি না। না থাকলে এই config-গুলো তাতে যোগ করুন:

```txt
CONFIG_KPROBES=y
CONFIG_HAVE_KPROBES=y
CONFIG_KPROBE_EVENTS=y
```

এখন kernel আবার বিল্ড করলে KernelSU ঠিকভাবে কাজ করার কথা।

যদি দেখেন KPROBES তখনও চালু হয়নি, তাহলে `CONFIG_MODULES` চালু করে দেখতে পারেন। তাতেও সমাধান না হলে `make menuconfig` ব্যবহার করে KPROBES-এর অন্যান্য dependency খুঁজে দেখুন।

তবে KernelSU ইন্টিগ্রেট করার পর যদি bootloop-এ পড়েন, তাহলে এর মানে হতে পারে **আপনার kernel-এ kprobe ঠিকমতো কাজ করছে না (broken)**; অর্থাৎ আপনাকে kprobe-এর bug ঠিক করতে হবে, নয়তো অন্য উপায় ব্যবহার করতে হবে।

::: tip KPROBE BROKEN কি না কীভাবে বুঝবেন？
`KernelSU/kernel/ksu.c`-তে `ksu_sucompat_init()` ও `ksu_ksud_init()` comment out করে দিন। এতে ডিভাইস স্বাভাবিকভাবে boot হলে ধরে নেওয়া যায় kprobe সম্ভবত broken।
:::

::: info PRE-GKI-তে মডিউল UMOUNT ফিচার কীভাবে চালু করবেন?
আপনার kernel 5.9-এর চেয়ে পুরোনো হলে `fs/namespace.c`-তে `path_umount` backport করতে হবে। "Umount module" ফিচার ঠিকভাবে কাজ করার জন্য এটি আবশ্যক। `path_umount` backport না করলে "Umount module" ফিচার কাজ করবে না। এটি কীভাবে করতে হয় সে বিষয়ে আরও তথ্য এই পেজের শেষে পাবেন।
:::

## Kernel সোর্স ম্যানুয়ালি পরিবর্তন করা {#manually-modify-the-kernel-source}

আপনার kernel-এ যদি kprobe কাজ না করে (upstream-এর কোনো bug-এর কারণে, অথবা kernel 4.8-এর চেয়ে পুরোনো হওয়ার কারণে), তাহলে নিচের পদ্ধতিটি চেষ্টা করে দেখতে পারেন:

প্রথমে আপনার kernel সোর্স ট্রিতে KernelSU যোগ করুন:

```sh
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s v0.9.5
```

মনে রাখবেন, কিছু ডিভাইসে আপনার defconfig থাকতে পারে `arch/arm64/configs`-এ, আবার কোনো কোনো ক্ষেত্রে থাকতে পারে `arch/arm64/configs/vendor/your_defconfig`-এ। যে defconfig-ই ব্যবহার করুন না কেন, তাতে `CONFIG_KSU` অবশ্যই সেট করুন: চালু করতে `y`, বন্ধ করতে `n`। যেমন, চালু করতে চাইলে আপনার defconfig-এ নিচের লাইনগুলো থাকতে হবে:

```txt
# KernelSU
CONFIG_KSU=y
```

এরপর kernel সোর্সে KernelSU-এর call-গুলো যোগ করুন। রেফারেন্সের জন্য নিচে কিছু প্যাচ দেওয়া হলো:

::: code-group

```diff[exec.c]
diff --git a/fs/exec.c b/fs/exec.c
index ac59664eaecf..bdd585e1d2cc 100644
--- a/fs/exec.c
+++ b/fs/exec.c
@@ -1890,11 +1890,14 @@ static int __do_execve_file(int fd, struct filename *filename,
 	return retval;
 }

+#ifdef CONFIG_KSU
+extern bool ksu_execveat_hook __read_mostly;
+extern int ksu_handle_execveat(int *fd, struct filename **filename_ptr, void *argv,
+			void *envp, int *flags);
+extern int ksu_handle_execveat_sucompat(int *fd, struct filename **filename_ptr,
+				 void *argv, void *envp, int *flags);
+#endif
 static int do_execveat_common(int fd, struct filename *filename,
 			      struct user_arg_ptr argv,
 			      struct user_arg_ptr envp,
 			      int flags)
 {
+   #ifdef CONFIG_KSU
+	if (unlikely(ksu_execveat_hook))
+		ksu_handle_execveat(&fd, &filename, &argv, &envp, &flags);
+	else
+		ksu_handle_execveat_sucompat(&fd, &filename, &argv, &envp, &flags);
+   #endif
 	return __do_execve_file(fd, filename, argv, envp, flags, NULL);
 }
```
```diff[open.c]
diff --git a/fs/open.c b/fs/open.c
index 05036d819197..965b84d486b8 100644
--- a/fs/open.c
+++ b/fs/open.c
@@ -348,6 +348,8 @@ SYSCALL_DEFINE4(fallocate, int, fd, int, mode, loff_t, offset, loff_t, len)
 	return ksys_fallocate(fd, mode, offset, len);
 }

+#ifdef CONFIG_KSU
+extern int ksu_handle_faccessat(int *dfd, const char __user **filename_user, int *mode,
+			 int *flags);
+#endif
 /*
  * access() needs to use the real uid/gid, not the effective uid/gid.
  * We do this by temporarily clearing all FS-related capabilities and
@@ -355,6 +357,7 @@ SYSCALL_DEFINE4(fallocate, int, fd, int, mode, loff_t, offset, loff_t, len)
  */
 long do_faccessat(int dfd, const char __user *filename, int mode)
 {
 	const struct cred *old_cred;
 	struct cred *override_cred;
 	struct path path;
 	struct inode *inode;
 	struct vfsmount *mnt;
 	int res;
 	unsigned int lookup_flags = LOOKUP_FOLLOW;
+   #ifdef CONFIG_KSU
+	ksu_handle_faccessat(&dfd, &filename, &mode, NULL);
+   #endif
 
 	if (mode & ~S_IRWXO)	/* where's F_OK, X_OK, W_OK, R_OK? */
 		return -EINVAL;
```
```diff[read_write.c]
diff --git a/fs/read_write.c b/fs/read_write.c
index 650fc7e0f3a6..55be193913b6 100644
--- a/fs/read_write.c
+++ b/fs/read_write.c
@@ -434,10 +434,14 @@ ssize_t kernel_read(struct file *file, void *buf, size_t count, loff_t *pos)
 }
 EXPORT_SYMBOL(kernel_read);

+#ifdef CONFIG_KSU
+extern bool ksu_vfs_read_hook __read_mostly;
+extern int ksu_handle_vfs_read(struct file **file_ptr, char __user **buf_ptr,
+			size_t *count_ptr, loff_t **pos);
+#endif
 ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
 {
 	ssize_t ret;
+   #ifdef CONFIG_KSU 
+	if (unlikely(ksu_vfs_read_hook))
+		ksu_handle_vfs_read(&file, &buf, &count, &pos);
+   #endif
+
 	if (!(file->f_mode & FMODE_READ))
 		return -EBADF;
 	if (!(file->f_mode & FMODE_CAN_READ))
```
```diff[stat.c]
diff --git a/fs/stat.c b/fs/stat.c
index 376543199b5a..82adcef03ecc 100644
--- a/fs/stat.c
+++ b/fs/stat.c
@@ -148,6 +148,8 @@ int vfs_statx_fd(unsigned int fd, struct kstat *stat,
 }
 EXPORT_SYMBOL(vfs_statx_fd);

+#ifdef CONFIG_KSU
+extern int ksu_handle_stat(int *dfd, const char __user **filename_user, int *flags);
+#endif
+
 /**
  * vfs_statx - Get basic and extra attributes by filename
  * @dfd: A file descriptor representing the base dir for a relative filename
@@ -170,6 +172,7 @@ int vfs_statx(int dfd, const char __user *filename, int flags,
 	int error = -EINVAL;
 	unsigned int lookup_flags = LOOKUP_FOLLOW | LOOKUP_AUTOMOUNT;

+   #ifdef CONFIG_KSU
+	ksu_handle_stat(&dfd, &filename, &flags);
+   #endif
 	if ((flags & ~(AT_SYMLINK_NOFOLLOW | AT_NO_AUTOMOUNT |
 		       AT_EMPTY_PATH | KSTAT_QUERY_FLAGS)) != 0)
 		return -EINVAL;
```

:::

Kernel সোর্সে এই চারটি ফাংশন খুঁজে পাওয়ার কথা:

1. `do_faccessat`, সাধারণত `fs/open.c`-তে থাকে
2. `do_execveat_common`, সাধারণত `fs/exec.c`-তে থাকে
3. `vfs_read`, সাধারণত `fs/read_write.c`-তে থাকে
4. `vfs_statx`, সাধারণত `fs/stat.c`-তে থাকে

আপনার kernel-এ `vfs_statx` ফাংশন না থাকলে তার বদলে `vfs_fstatat` ব্যবহার করুন:

```diff
diff --git a/fs/stat.c b/fs/stat.c
index 068fdbcc9e26..5348b7bb9db2 100644
--- a/fs/stat.c
+++ b/fs/stat.c
@@ -87,6 +87,8 @@ int vfs_fstat(unsigned int fd, struct kstat *stat)
 }
 EXPORT_SYMBOL(vfs_fstat);

+#ifdef CONFIG_KSU
+extern int ksu_handle_stat(int *dfd, const char __user **filename_user, int *flags);
+#endif
 int vfs_fstatat(int dfd, const char __user *filename, struct kstat *stat,
 		int flag)
 {
@@ -94,6 +96,8 @@ int vfs_fstatat(int dfd, const char __user *filename, struct kstat *stat,
 	int error = -EINVAL;
 	unsigned int lookup_flags = 0;
+   #ifdef CONFIG_KSU 
+	ksu_handle_stat(&dfd, &filename, &flag);
+   #endif
+
 	if ((flag & ~(AT_SYMLINK_NOFOLLOW | AT_NO_AUTOMOUNT |
 		      AT_EMPTY_PATH)) != 0)
 		goto out;
```

4.17-এর আগের kernel-এ `do_faccessat` খুঁজে না পেলে সরাসরি `faccessat` syscall-এর definition-এ গিয়ে সেখানেই call-টি বসিয়ে দিন:

```diff
diff --git a/fs/open.c b/fs/open.c
index 2ff887661237..e758d7db7663 100644
--- a/fs/open.c
+++ b/fs/open.c
@@ -355,6 +355,9 @@ SYSCALL_DEFINE4(fallocate, int, fd, int, mode, loff_t, offset, loff_t, len)
 	return error;
 }

+#ifdef CONFIG_KSU
+extern int ksu_handle_faccessat(int *dfd, const char __user **filename_user, int *mode,
+			        int *flags);
+#endif
+
 /*
  * access() needs to use the real uid/gid, not the effective uid/gid.
  * We do this by temporarily clearing all FS-related capabilities and
@@ -370,6 +373,8 @@ SYSCALL_DEFINE3(faccessat, int, dfd, const char __user *, filename, int, mode)
 	int res;
 	unsigned int lookup_flags = LOOKUP_FOLLOW;
+   #ifdef CONFIG_KSU
+	ksu_handle_faccessat(&dfd, &filename, &mode, NULL);
+   #endif
+
 	if (mode & ~S_IRWXO)	/* where's F_OK, X_OK, W_OK, R_OK? */
 		return -EINVAL;
```

### Safe Mode {#safe-mode}

KernelSU-এর বিল্ট-ইন Safe Mode চালু করতে `drivers/input/input.c`-এর `input_handle_event` ফাংশনটি পরিবর্তন করতে হবে:

::: tip
এই ফিচারটি চালু করার জন্য জোরালো পরামর্শ দেওয়া হচ্ছে; bootloop ঠেকাতে এটি খুবই কাজের!
:::

```diff
diff --git a/drivers/input/input.c b/drivers/input/input.c
index 45306f9ef247..815091ebfca4 100755
--- a/drivers/input/input.c
+++ b/drivers/input/input.c
@@ -367,10 +367,13 @@ static int input_get_disposition(struct input_dev *dev,
 	return disposition;
 }

+#ifdef CONFIG_KSU
+extern bool ksu_input_hook __read_mostly;
+extern int ksu_handle_input_handle_event(unsigned int *type, unsigned int *code, int *value);
+#endif
+
 static void input_handle_event(struct input_dev *dev,
 			       unsigned int type, unsigned int code, int value)
 {
	int disposition = input_get_disposition(dev, type, code, &value);
+   #ifdef CONFIG_KSU
+	if (unlikely(ksu_input_hook))
+		ksu_handle_input_handle_event(&type, &code, &value);
+   #endif
 
 	if (disposition != INPUT_IGNORE_EVENT && type != EV_SYN)
 		add_input_randomness(type, code, value);
```

::: info ভুল করে SAFE MODE-এ ঢুকে যাচ্ছেন?
আপনি যদি ম্যানুয়াল ইন্টিগ্রেশন ব্যবহার করেন অথচ `CONFIG_KPROBES` বন্ধ না করেন, তাহলে boot হওয়ার পর Volume down বাটন চেপেই ব্যবহারকারী Safe Mode চালু করে ফেলতে পারবেন! তাই ম্যানুয়াল ইন্টিগ্রেশন ব্যবহার করলে `CONFIG_KPROBES` বন্ধ করা আবশ্যক!
:::

### টার্মিনালে `pm` চালানো যাচ্ছে না? {#failed-to-execute-pm-in-terminal}

আপনাকে `fs/devpts/inode.c` পরিবর্তন করতে হবে। রেফারেন্স:

```diff
diff --git a/fs/devpts/inode.c b/fs/devpts/inode.c
index 32f6f1c68..d69d8eca2 100644
--- a/fs/devpts/inode.c
+++ b/fs/devpts/inode.c
@@ -602,6 +602,8 @@ struct dentry *devpts_pty_new(struct pts_fs_info *fsi, int index, void *priv)
        return dentry;
 }

+#ifdef CONFIG_KSU
+extern int ksu_handle_devpts(struct inode*);
+#endif
+
 /**
  * devpts_get_priv -- get private data for a slave
  * @pts_inode: inode of the slave
@@ -610,6 +612,7 @@ struct dentry *devpts_pty_new(struct pts_fs_info *fsi, int index, void *priv)
  */
 void *devpts_get_priv(struct dentry *dentry)
 {
+       #ifdef CONFIG_KSU
+       ksu_handle_devpts(dentry->d_inode);
+       #endif
        if (dentry->d_sb->s_magic != DEVPTS_SUPER_MAGIC)
                return NULL;
        return dentry->d_fsdata;
```

### path_umount কীভাবে backport করবেন {#how-to-backport-path-umount}

5.9 থেকে `path_umount` ম্যানুয়ালি backport করে pre-GKI kernel-এ "Umount modules" ফিচারটি সচল করা যায়। রেফারেন্স হিসেবে এই প্যাচটি ব্যবহার করতে পারেন:

```diff
--- a/fs/namespace.c
+++ b/fs/namespace.c
@@ -1739,6 +1739,39 @@ static inline bool may_mandlock(void)
 }
 #endif

+static int can_umount(const struct path *path, int flags)
+{
+	struct mount *mnt = real_mount(path->mnt);
+
+	if (flags & ~(MNT_FORCE | MNT_DETACH | MNT_EXPIRE | UMOUNT_NOFOLLOW))
+		return -EINVAL;
+	if (!may_mount())
+		return -EPERM;
+	if (path->dentry != path->mnt->mnt_root)
+		return -EINVAL;
+	if (!check_mnt(mnt))
+		return -EINVAL;
+	if (mnt->mnt.mnt_flags & MNT_LOCKED) /* Check optimistically */
+		return -EINVAL;
+	if (flags & MNT_FORCE && !capable(CAP_SYS_ADMIN))
+		return -EPERM;
+	return 0;
+}
+
+int path_umount(struct path *path, int flags)
+{
+	struct mount *mnt = real_mount(path->mnt);
+	int ret;
+
+	ret = can_umount(path, flags);
+	if (!ret)
+		ret = do_umount(mnt, flags);
+
+	/* we mustn't call path_put() as that would clear mnt_expiry_mark */
+	dput(path->dentry);
+	mntput_no_expire(mnt);
+	return ret;
+}
 /*
  * Now umount can handle mount points as well as block devices.
  * This is important for filesystems which use unnamed block devices.
```

সবশেষে kernel আবার বিল্ড করুন; এবার KernelSU ঠিকভাবে কাজ করার কথা।
