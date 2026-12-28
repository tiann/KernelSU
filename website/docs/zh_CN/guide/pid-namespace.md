# 在 PID 命名空间中运行 Android

在手机或虚拟机上，Android 的 `init` 是整个系统的 pid 1。容器宿主也可以把 Android 的 `/init` 作为子 PID 命名空间的 pid 1 启动（`clone(CLONE_NEWPID | ...)`），宿主自己的守护进程仍是全局 pid 1。KernelSU 支持这两种布局：KernelSU 所说的 “init” 都指 Android 的 init，Android PID 命名空间之外的进程（宿主）完全不会被当作 Android。

这需要运行中的内核启用 `CONFIG_PID_NS=y`。KernelSU 在加载时检测该能力，因此按 GKI KMI 编译的 LKM 也可用于启用了它的兼容内核。原版 GKI 内核未启用该选项，对其没有任何影响。

## `pidns` 参数

| 取值 | 含义 |
| --- | --- |
| `auto`（默认） | Android 所在的命名空间即其 init 所在的命名空间。若全局 pid 1 已运行在 Android init 的 SELinux 域中，则为初始命名空间；否则在 Android 内部 late load，或由子命名空间的 pid 1 加载（例如容器中的 ksuinit）时立即确定；其余情况由第一个执行 `/system/bin/init selinux_setup` 或 `second_stage` 的 pid 1 确定，在手机上就是全局 pid 1。 |
| `init` | Android 运行在初始命名空间，行为与手机完全一致。 |
| `child` | Android 运行在子命名空间，初始命名空间中的任何进程都不是 Android，即使 Android 的 init 尚未启动。推荐容器宿主使用。 |

与其他 KernelSU 参数的传递方式相同：加载模块时传入 `pidns=child`；内置 KernelSU 则在内核命令行中加入 `kernelsu.pidns=child`。

## 要求与限制

- Android 的 `/init`（或 ksuinit）必须是其命名空间的 pid 1，不支持在其前面套一层 `tini` 之类的 init shim。
- Android 的 PID 命名空间必须归属于初始 user 命名空间，即由特权宿主创建，而不是在 user 命名空间内创建。rootless 容器或非特权用户创建的 PID 命名空间不会被识别为 Android 的命名空间。
- 请在容器启动前加载 KernelSU，或在 Android 内部通过 ksud late load。使用 `pidns=child` 时，任何宿主进程加载都会等待 Android 的 init；使用 `auto` 时，由全局 pid 1 以外的宿主进程加载会被视为 late load，因此容器宿主请使用 `child`。
- 每次加载 KernelSU 只处理一次 Android 启动。容器停止后，需先卸载模块并重新加载，再启动新的容器（内置 KernelSU 需重启宿主）。在此之前 KernelSU 仍绑定旧的命名空间，不会作用于新的命名空间。
- Android 的命名空间确定之后，宿主进程不会被 hook，也无法获取 KernelSU 驱动或使用其 ioctl；使用 `child` 时，在确定之前任何进程都无法获取。使用全局挂载命名空间的 root profile 会进入 Android init 的挂载命名空间，而不是宿主的。
- 请以拥有完整权限的 root 进程加载 KernelSU：其自身凭据复制自加载者。
- su 日志中的 PID 为 Android 内部看到的 PID。
- ksud 通过 Android 自己的 procfs 解析 `/proc/1`（由 Android 第一阶段 init 挂载）。请勿把宿主的 `/proc` bind mount 进容器。
