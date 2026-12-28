---
description: How KernelSU supports Android running as pid 1 of a child PID namespace, as in container hosts that run one Android instance per Linux host, and the pidns kernel module parameter.
---

# Android in a PID namespace

On a phone or a VM, Android's `init` is pid 1 of the whole system. A container host can instead start Android's `/init` as pid 1 of a child PID namespace (`clone(CLONE_NEWPID | ...)`), while the host's own daemon stays global pid 1. KernelSU supports both layouts: whatever it calls "init" is Android's init, and processes outside Android's PID namespace (the host) are not treated as Android at all.

This needs a running kernel with `CONFIG_PID_NS=y`. KernelSU detects it at load time, so the LKM built for a GKI KMI also works on a compatible kernel that enables it. Stock GKI kernels have it disabled, and nothing changes for them.

## The `pidns` parameter

| Value | Meaning |
| --- | --- |
| `auto` (default) | Android's namespace is the one its init runs in. It is the initial one if global pid 1 already runs in Android init's SELinux domain. Otherwise a late load from inside Android, or a load by pid 1 of a child namespace (e.g. ksuinit in a container), decides it right away, and in all other cases the first `/system/bin/init selinux_setup` or `second_stage` exec by a pid 1 decides it, which on a phone is global pid 1. |
| `init` | Android runs in the initial namespace, exactly as on a phone. |
| `child` | Android runs in a child namespace and nothing in the initial namespace is Android, even before Android's init starts. Recommended for container hosts. |

Pass it like any other KernelSU parameter: `pidns=child` when loading the module, or `kernelsu.pidns=child` on the kernel command line for a built-in KernelSU.

## Requirements and limits

- Android's `/init` (or ksuinit) must be pid 1 of its namespace. An init shim such as `tini` in front of it is not supported.
- Android's PID namespace must be owned by the initial user namespace, i.e. created by a privileged host rather than inside a user namespace. PID namespaces of rootless containers or unprivileged users are never taken as Android's.
- Load KernelSU before the container starts, or late-load it from inside Android with ksud. With `pidns=child`, a load from any host process waits for Android's init; with `auto`, a load from a host process other than global pid 1 is taken as a late load, so use `child` on container hosts.
- KernelSU handles one Android boot per load. After the container stops, unload the module and load it again before starting a new one (reboot the host for a built-in KernelSU). Until then KernelSU stays bound to the old namespace and leaves a new one alone.
- Once Android's namespace is decided, host processes are not hooked and cannot get the KernelSU driver or use its ioctls. With `child`, nothing can until it is decided. A root profile with the global mount namespace joins Android init's mount namespace, never the host's.
- Load KernelSU as a fully privileged root process: its own credentials are copied from the loader.
- PIDs in the su log are the ones Android sees.
- ksud resolves `/proc/1` through Android's own procfs, which Android's first stage init mounts. Do not bind-mount the host's `/proc` into the container.
