---
description: Guía archivada para integrar KernelSU en kernels no GKI mediante kprobe o con cambios manuales en el código fuente. El soporte oficial para kernels no GKI terminó en KernelSU v1.0.
---

# Integración en dispositivos no GKI {#integrate-for-non-gki-devices}

::: warning
Este documento se conserva únicamente como referencia de archivo y ya no se mantiene.
Desde KernelSU v1.0 se abandonó el soporte oficial para dispositivos no GKI.
:::

KernelSU puede integrarse en kernels no GKI y fue adaptado (backport) a la versión 4.14 y anteriores.

Debido a la fragmentación de los kernels no GKI, no existe una forma universal de compilarlos; por lo tanto, no es posible proporcionar un boot.img para dispositivos no GKI. Sin embargo, es posible compilar por cuenta propia el kernel con KernelSU integrado.

En primer lugar, hay que ser capaz de compilar un kernel arrancable a partir del código fuente del kernel. Si el kernel no es de código abierto, será difícil ejecutar KernelSU en el dispositivo.

Si es posible compilar un kernel arrancable, hay dos formas de integrar KernelSU en el código fuente del kernel:

1. Automáticamente con `kprobe`
2. Manualmente

## Integración con kprobe {#integrate-with-kprobe}

KernelSU usa kprobe para sus hooks del kernel. Si kprobe funciona de forma fiable en el kernel, se recomienda integrar KernelSU de esta manera.

Primero, hay que añadir KernelSU al árbol de fuentes del kernel:

```sh
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s v0.9.5
```

::: info
[KernelSU 1.0 y las versiones posteriores ya no son compatibles con kernels no GKI](https://github.com/tiann/KernelSU/issues/1705). La última versión compatible es `v0.9.5`, así que hay que asegurarse de usar la versión correcta.
:::

A continuación, hay que comprobar si kprobe está activado en la configuración del kernel. Si no lo está, hay que añadirle estas opciones:

```txt
CONFIG_KPROBES=y
CONFIG_HAVE_KPROBES=y
CONFIG_KPROBE_EVENTS=y
```

Ahora, al volver a compilar el kernel, KernelSU debería funcionar correctamente.

Si KPROBES sigue sin estar activado, se puede probar a activar `CONFIG_MODULES`. Si eso no resuelve el problema, se puede usar `make menuconfig` para buscar otras dependencias de KPROBES.

Sin embargo, si se produce un bootloop después de integrar KernelSU, esto puede indicar que **kprobe está roto en el kernel**, lo que significa que hay que corregir el error de kprobe o usar la otra forma de integración.

::: tip ¿CÓMO COMPROBAR SI KPROBE ESTÁ ROTO?
Comentar `ksu_sucompat_init()` y `ksu_ksud_init()` en `KernelSU/kernel/ksu.c`. Si el dispositivo arranca con normalidad, es posible que kprobe esté roto.
:::

::: info ¿CÓMO HACER QUE FUNCIONE EL DESMONTAJE DE MÓDULOS EN KERNELS ANTERIORES A GKI?
Si el kernel es anterior a la versión 5.9, hay que hacer el backport de `path_umount` a `fs/namespace.c`. Esto es necesario para que la función "Desmontar módulos" funcione correctamente. Si no se hace el backport de `path_umount`, la función "Desmontar módulos" no funcionará. Al final de esta página hay más información sobre cómo hacerlo.
:::

## Modificación manual del código fuente del kernel {#manually-modify-the-kernel-source}

Si kprobe no funciona en el kernel, ya sea por un error upstream o porque el kernel es anterior a la versión 4.8, se puede probar el siguiente enfoque:

Primero, hay que añadir KernelSU al árbol de fuentes del kernel:

```sh
curl -LSs "https://raw.githubusercontent.com/tiann/KernelSU/main/kernel/setup.sh" | bash -s v0.9.5
```

Hay que tener en cuenta que, en algunos dispositivos, el defconfig puede encontrarse en `arch/arm64/configs` o, en otros casos, en `arch/arm64/configs/vendor/your_defconfig`. Sea cual sea el defconfig que se use, hay que asegurarse de definir `CONFIG_KSU` con `y` para activarlo o con `n` para desactivarlo. Por ejemplo, si se opta por activarlo, el defconfig debe contener la siguiente cadena:

```txt
# KernelSU
CONFIG_KSU=y
```

A continuación, hay que añadir las llamadas de KernelSU al código fuente del kernel. Estos son algunos parches de referencia:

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

Hay que localizar estas cuatro funciones en el código fuente del kernel:

1. `do_faccessat`, normalmente en `fs/open.c`
2. `do_execveat_common`, normalmente en `fs/exec.c`
3. `vfs_read`, normalmente en `fs/read_write.c`
4. `vfs_statx`, normalmente en `fs/stat.c`

Si el kernel no tiene la función `vfs_statx`, hay que usar `vfs_fstatat` en su lugar:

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

En los kernels anteriores a la versión 4.17, si no se encuentra `do_faccessat`, basta con ir a la definición de la syscall `faccessat` y colocar ahí la llamada:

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

### Modo seguro {#safe-mode}

Para habilitar el Modo seguro integrado de KernelSU, hay que modificar la función `input_handle_event` en `drivers/input/input.c`:

::: tip
Se recomienda encarecidamente habilitar esta función, ya que resulta muy útil para evitar bootloops.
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

::: info ¿SE ENTRA EN EL MODO SEGURO POR ACCIDENTE?
Si se usa la integración manual y no se desactiva `CONFIG_KPROBES`, el usuario podrá activar el Modo seguro pulsando el botón de bajar volumen después del arranque. Por lo tanto, si se usa la integración manual, es necesario desactivar `CONFIG_KPROBES`.
:::

### ¿Falla la ejecución de `pm` en el terminal? {#failed-to-execute-pm-in-terminal}

Hay que modificar `fs/devpts/inode.c`. Referencia:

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

### Cómo hacer el backport de path_umount {#how-to-backport-path-umount}

Es posible hacer que la función "Desmontar módulos" funcione en kernels anteriores a GKI haciendo manualmente el backport de `path_umount` desde la versión 5.9. Se puede usar este parche como referencia:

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

Por último, hay que compilar de nuevo el kernel y KernelSU debería funcionar correctamente.
