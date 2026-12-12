---
description: kprobe या सोर्स में मैन्युअल बदलावों के ज़रिए non-GKI kernel में KernelSU इंटीग्रेट करने की आर्काइव की गई गाइड। non-GKI का आधिकारिक सपोर्ट KernelSU v1.0 में खत्म हो गया।
---

# non-GKI डिवाइस के लिए इंटीग्रेट करना {#integrate-for-non-gki-devices}

::: warning
यह डॉक्यूमेंट सिर्फ़ आर्काइव के तौर पर संदर्भ के लिए रखा गया है और अब इसे मेंटेन नहीं किया जाता।
KernelSU v1.0 से हमने non-GKI डिवाइस का आधिकारिक सपोर्ट बंद कर दिया है।
:::

KernelSU को non-GKI kernel में इंटीग्रेट किया जा सकता है, और इसे 4.14 और उससे पुराने वर्शन तक backport किया गया था।

non-GKI kernel में बहुत ज़्यादा बिखराव (fragmentation) होने की वजह से हमारे पास इन्हें बिल्ड करने का कोई एक सर्वमान्य तरीका नहीं है; इसलिए हम non-GKI boot.img उपलब्ध नहीं करा सकते। हालाँकि, आप KernelSU इंटीग्रेट करके kernel खुद बिल्ड कर सकते हैं।

सबसे पहले, आपको kernel के सोर्स कोड से बूट होने लायक kernel बिल्ड करना आना चाहिए। अगर kernel ओपन सोर्स नहीं है, तो आपके डिवाइस पर KernelSU चलाना मुश्किल है।

अगर आप बूट होने लायक kernel बिल्ड कर सकते हैं, तो kernel के सोर्स कोड में KernelSU इंटीग्रेट करने के दो तरीके हैं:

1. `kprobe` के साथ अपने-आप
2. मैन्युअल तरीके से

## kprobe के साथ इंटीग्रेट करना {#integrate-with-kprobe}

KernelSU अपने kernel hook के लिए kprobe का इस्तेमाल करता है। अगर kprobe आपके kernel पर भरोसेमंद तरीके से चलता है, तो हम KernelSU को इसी तरीके से इंटीग्रेट करने की सलाह देते हैं।

सबसे पहले, KernelSU को अपने kernel source tree में जोड़ें:

```sh
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s v0.9.5
```

::: info
[KernelSU 1.0 और उसके बाद के वर्शन अब non-GKI kernel को सपोर्ट नहीं करते](https://github.com/tiann/KernelSU/issues/1705)। आख़िरी सपोर्टेड वर्शन `v0.9.5` है, इसलिए सही वर्शन इस्तेमाल करना न भूलें।
:::

इसके बाद, जाँचें कि आपके kernel config में kprobe चालू है या नहीं। अगर नहीं है, तो उसमें ये config जोड़ें:

```txt
CONFIG_KPROBES=y
CONFIG_HAVE_KPROBES=y
CONFIG_KPROBE_EVENTS=y
```

अब जब आप अपना kernel दोबारा बिल्ड करेंगे, तो KernelSU को सही ढंग से काम करना चाहिए।

अगर आप पाते हैं कि KPROBES अब भी चालू नहीं है, तो `CONFIG_MODULES` चालू करके देखें। अगर इससे भी समस्या हल न हो, तो `make menuconfig` की मदद से KPROBES की दूसरी dependencies खोजें।

हालाँकि, अगर KernelSU इंटीग्रेट करने के बाद आपको bootloop का सामना करना पड़े, तो इसका मतलब हो सकता है कि **आपके kernel में kprobe ठीक से काम नहीं कर रहा (broken है)**। ऐसे में आपको kprobe का बग ठीक करना चाहिए या कोई दूसरा तरीका अपनाना चाहिए।

::: tip कैसे जाँचें कि KPROBE खराब है या नहीं?
`KernelSU/kernel/ksu.c` में `ksu_sucompat_init()` और `ksu_ksud_init()` को comment out कर दें। अगर डिवाइस सामान्य रूप से बूट हो जाता है, तो हो सकता है कि kprobe खराब हो।
:::

::: info GKI से पहले के kernel पर मॉड्यूल umount फ़ीचर कैसे चालू करें?
अगर आपका kernel 5.9 से पुराना है, तो आपको `path_umount` को `fs/namespace.c` में backport करना चाहिए। "Umount module" फ़ीचर के सही ढंग से काम करने के लिए यह ज़रूरी है। अगर आप `path_umount` को backport नहीं करते, तो "Umount module" फ़ीचर काम नहीं करेगा। यह कैसे करना है, इसकी ज़्यादा जानकारी इस पेज के आख़िर में मिलेगी।
:::

## Kernel सोर्स में मैन्युअल बदलाव करना {#manually-modify-the-kernel-source}

अगर kprobe आपके kernel पर काम नहीं करता—चाहे किसी upstream बग की वजह से या इसलिए कि आपका kernel 4.8 से पुराना है—तो आप यह तरीका आज़मा सकते हैं:

सबसे पहले, KernelSU को अपने kernel source tree में जोड़ें:

```sh
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s v0.9.5
```

ध्यान रखें कि कुछ डिवाइस पर आपका defconfig `arch/arm64/configs` में हो सकता है, और कुछ मामलों में यह `arch/arm64/configs/vendor/your_defconfig` पर हो सकता है। आप चाहे जो भी defconfig इस्तेमाल कर रहे हों, उसमें `CONFIG_KSU` ज़रूर सेट करें: चालू करने के लिए `y` और बंद करने के लिए `n`। उदाहरण के लिए, अगर आप इसे चालू करना चुनते हैं, तो आपके defconfig में यह स्ट्रिंग होनी चाहिए:

```txt
# KernelSU
CONFIG_KSU=y
```

इसके बाद, kernel सोर्स में KernelSU के कॉल जोड़ें। संदर्भ के लिए नीचे कुछ पैच दिए गए हैं:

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

आपको kernel सोर्स में ये चार फ़ंक्शन ढूँढने होंगे:

1. `do_faccessat`, आम तौर पर `fs/open.c` में
2. `do_execveat_common`, आम तौर पर `fs/exec.c` में
3. `vfs_read`, आम तौर पर `fs/read_write.c` में
4. `vfs_statx`, आम तौर पर `fs/stat.c` में

अगर आपके kernel में `vfs_statx` फ़ंक्शन नहीं है, तो उसकी जगह `vfs_fstatat` इस्तेमाल करें:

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

4.17 से पुराने kernel में, अगर आपको `do_faccessat` न मिले, तो सीधे `faccessat` syscall की definition पर जाएँ और कॉल वहीं रख दें:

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

KernelSU का बिल्ट-इन Safe Mode चालू करने के लिए, आपको `drivers/input/input.c` में `input_handle_event` फ़ंक्शन में बदलाव करना होगा:

::: tip
इस फ़ीचर को चालू करने की पुरज़ोर सलाह दी जाती है, bootloop से बचने में यह बहुत काम आता है!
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

::: info गलती से Safe Mode में चले जाते हैं?
अगर आप मैन्युअल इंटीग्रेशन इस्तेमाल कर रहे हैं और `CONFIG_KPROBES` को बंद नहीं करते, तो यूज़र बूट होने के बाद वॉल्यूम डाउन बटन दबाकर Safe Mode ट्रिगर कर सकेगा! इसलिए, अगर आप मैन्युअल इंटीग्रेशन इस्तेमाल कर रहे हैं, तो `CONFIG_KPROBES` को बंद करना ज़रूरी है!
:::

### टर्मिनल में `pm` नहीं चल रहा? {#failed-to-execute-pm-in-terminal}

आपको `fs/devpts/inode.c` में बदलाव करना होगा। संदर्भ के लिए:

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

### path_umount को backport कैसे करें {#how-to-backport-path-umount}

5.9 से `path_umount` को मैन्युअल तरीके से backport करके आप GKI से पहले के kernel पर "Umount modules" फ़ीचर चालू कर सकते हैं। संदर्भ के लिए आप यह पैच इस्तेमाल कर सकते हैं:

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

आख़िर में, अपना kernel दोबारा बिल्ड करें, और KernelSU को सही ढंग से काम करना चाहिए।
