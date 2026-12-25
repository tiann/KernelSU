//! LifeHide v3: 让 zygote 重启后仍然拿到「像冷启动」的小号 pid。
//!
//! ## 为什么不用 ns_last_pid
//!
//! 本机内核 `# CONFIG_CHECKPOINT_RESTORE is not set`、`# CONFIG_PID_NS is not set`，
//! `/proc/sys/kernel/ns_last_pid` 根本不存在。此路已死。
//!
//! ## 为什么 v2 的守护不生效
//!
//! v2 用 `init.svc.zygote` 属性的 `__system_property_wait` 做事件源。
//! 但实测证明：`setprop ctl.restart zygote` 期间 `init.svc.zygote` 从不离开
//! `running`（init 是原地 kill+fork，不经过 stopped 状态）。所以守护永远
//! 卡在「等它离开 running」的第一跳上，一次都不会被唤醒。
//!
//! ## v3 方案：pidfd + poll 监听进程死亡
//!
//! 用 `pidfd_open(zygote_pid)` 拿到一个指向该进程的内核句柄，然后 `poll()` 等
//! `POLLIN`。进程一死 pidfd 立刻可读，这是内核直接投递的事件：
//! - 零轮询、零唤醒、零耗电（任务在 poll 里睡眠，CPU 占用恒为 0）；
//! - 100% 可靠，与属性系统无关；
//! - 进程复活后重新 open 一个新 pidfd 继续监听，形成闭环。
//!
//! 触发后执行与 `hide_jailbreak_statu/action.sh` 完全一致的净化：
//! 纯用户态 fork 耗号把 pid 计数器推到回绕并越过 TARGET，然后
//! `setprop ctl.restart zygote`，让新 zygote 领到小号。
//!
//! **绝不写任何 /proc/sys/kernel/ 参数。** 把 pid_max 写小会让 alloc_pid()
//! 在 [1, pid_max] 里找不到空闲号而失败，导致全系统 fork 瘫痪、黑屏死机。
//! 本文件只 fork、只 setprop、只 poll，不碰任何内核参数。
use log::{debug, info, warn};
use prop_rs_android::{resetprop::ResetProp, sys_prop};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    time::{Duration, Instant},
};

/// 耗号目标：留足余量，避免紧随其后的 zygote/zygote64 被其他线程顶出 PID_HI(4000)。
const TARGET_LAST_PID: i32 = 900;
/// 软重启 `start` 前预耗号窗口：给随后的批量 `start`（servicemanager/surfaceflinger/netd/64+32位 zygote）
/// 留出 2400~3500 个 PID 余量，确保 zygote 首次拉起即落入 [PID_LO, PID_HI]，全程零 SIGKILL。
const PRE_START_TARGET_PID: i32 = 500;
const PRE_START_READY_HI: i32 = 1600;
/// 软重启 pre-start burn 硬超时（batched CLONE_VM 实测全圈 ~450ms，10s 留足极端余量，超时绝不阻塞 `start`）。
const PRE_START_BURN_DEADLINE: Duration = Duration::from_secs(10);
/// 批量 clone 并发窗口：复用地址空间/FD/FS，零 copy_mm 开销。
const BURN_BATCH: usize = 32;
/// 回绕后距 target 剩余 <= 此值时切回 batch=1 精确贴窗，防止越过 [target, ready_hi]。
const BURN_FINE_MARGIN: i32 = 128;
/// 认定为「像冷启动」的 pid 上下界。
const PID_LO: i32 = 300;
const PID_HI: i32 = 4000;
/// 就位窗口上限，留出 1000 个 PID 给后续新拉起的 zygote 进程与线程。
const READY_PID_HI: i32 = PID_HI - 1000;
/// 单次 burn 的 fork 次数上限（一次完整回绕实测 ~11611 次，留三倍余量）。
const BURN_MAX: u32 = 40000;
/// 单次 burn 的时间上限。
const BURN_DEADLINE: Duration = Duration::from_secs(20);
/// 两次主动净化之间的最小间隔（防抖，避免连环重启）。
const ACTION_COOLDOWN: Duration = Duration::from_secs(45);
/// 每个守护进程生命周期内最多主动净化次数（防止重启风暴）。
const ACTION_BUDGET: u32 = 3;
/// 守护进程锁文件（记录守护 pid）。
const WATCHER_LOCK: &str = "/data/adb/ksu/.lifehide.lock";
/// 软重启锁文件（用于避让正在进行中的 soft-reboot，防止竞争重启 zygote）。
const SOFT_REBOOT_LOCK: &str = "/data/adb/ksu/soft_reboot.lock";
/// 紧急开关：存在即停手。
const KILL_SWITCH: &str = "/data/adb/ksu/.no_lifehide";
/// 本机 zygote 服务名（ColorOS 有私有 zygote_tango / zygote_next）。
const ZYGOTE_SVCS: &[&str] = &["zygote", "zygote64", "zygote_tango"];
/// 只对这些服务做 clean 判定（tango/next 是 ColorOS 私有，不属于 app 主 zygote）。
const JUDGE_SVCS: &[&str] = &["zygote", "zygote64"];
/// 真正要重启的服务（与 action.sh 一致，只重启主 zygote）。
const RESTART_SVC: &str = "zygote";

// ───────────────────────── 基础工具 ─────────────────────────

/// fork 一个空进程并立刻回收，返回子进程 pid。子进程 `_exit(0)`，不 exec。
fn fork_one() -> Option<i32> {
    // SAFETY: fork 后子进程立刻 _exit，不触碰任何共享状态（无分配、无锁）。
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return None;
    }
    if pid == 0 {
        unsafe { libc::_exit(0) }
    }
    let mut status = 0i32;
    // 循环 waitpid 防 EINTR
    loop {
        let r = unsafe { libc::waitpid(pid, &raw mut status, 0) };
        if r == pid {
            break;
        }
        if r < 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::EINTR) {
                break;
            }
        }
    }
    Some(pid)
}

/// 当前 pid_max（只读，绝不修改）。
fn pid_max() -> i32 {
    std::fs::read_to_string("/proc/sys/kernel/pid_max")
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(32768)
}

/// 惰性初始化 sys_prop，任何路径都能安全调用（幂等）。
fn ensure_props() {
    use std::sync::Once;
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        if let Err(e) = sys_prop::init() {
            warn!("lifehide: sys_prop::init failed: {e}");
        }
    });
}

const fn resetprop() -> ResetProp {
    ResetProp {
        skip_svc: true,
        persistent: false,
        persist_only: false,
        verbose: false,
        show_context: false,
        rebuild: false,
    }
}

/// 从 `/proc/<pid>/comm` 取进程名。
fn read_comm(pid: i32) -> Option<String> {
    let mut s = String::new();
    File::open(format!("/proc/{pid}/comm"))
        .ok()?
        .read_to_string(&mut s)
        .ok()?;
    while s.ends_with('\n') || s.ends_with('\r') {
        s.pop();
    }
    Some(s)
}

/// 从 `init.svc_debug_pid.<svc>` 取服务 pid（比扫 /proc 准）。
fn svc_pid(svc: &str) -> Option<i32> {
    ensure_props();
    let key = format!("init.svc_debug_pid.{svc}");
    resetprop().get(&key).and_then(|v| v.trim().parse().ok())
}

fn pid_alive(pid: i32) -> bool {
    pid > 1 && Path::new(&format!("/proc/{pid}")).exists()
}

fn pid_clean(pid: i32) -> bool {
    (PID_LO..=PID_HI).contains(&pid)
}

fn stop_requested() -> bool {
    Path::new(KILL_SWITCH).exists()
}

/// 检查 soft_reboot 是否正持有互斥锁；若正在软重启，watcher 应暂避，避免争抢 ctl.restart zygote。
fn soft_reboot_in_progress() -> bool {
    let Ok(file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(SOFT_REBOOT_LOCK)
    else {
        return false;
    };
    file.try_lock_shared().is_err()
}

/// 主 zygote 的 pid。
fn zygote_pid() -> Option<i32> {
    svc_pid(RESTART_SVC).filter(|p| pid_alive(*p))
}

/// zygote pid 状态。「没有 zygote」≠「脏」。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ZState {
    Absent,
    Clean,
    Dirty,
}

/// 只对主 zygote 判定（tango/next 不参与，避免误判）。
fn zygote_state() -> ZState {
    let mut seen = false;
    for svc in JUDGE_SVCS {
        let Some(pid) = svc_pid(svc) else {
            continue;
        };
        if !pid_alive(pid) {
            continue;
        }
        seen = true;
        if !pid_clean(pid) {
            debug!("lifehide: {svc} pid={pid} 脏");
            return ZState::Dirty;
        }
    }
    if seen { ZState::Clean } else { ZState::Absent }
}

// ───────────────────────── 耗号 ─────────────────────────

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct BurnStack([u8; 4096]);

/// aarch64 极速 clone：CLONE_VM|CLONE_FS|CLONE_FILES|SIGCHLD 跳过 copy_mm/fd/fs 复制，
/// 子进程零栈/零堆/零锁直接 `__NR_exit(0)`（实测 ~14 us/PID，比 serial fork 快 ~230 倍）。
#[cfg(target_arch = "aarch64")]
fn spawn_burn_child(stack_top: *mut u8) -> Option<i32> {
    let flags: u64 = (libc::CLONE_VM | libc::CLONE_FS | libc::CLONE_FILES | libc::SIGCHLD) as u64;
    let mut ret: i64;
    let nr: u64 = 220; // __NR_clone on arm64
    // SAFETY:
    // - `stack_top` 为 16 字节对齐的独立 4KB 缓冲顶部，子进程不碰栈/堆/TLS/锁，
    //   返回 0 后立刻执行 __NR_exit(0)（93），绝不返回到 Rust 代码。
    // - Linux arm64 svc #0 仅在父进程修改 x0（返回值），其他寄存器由内核保持；
    //   此处仍将 x8 标为 inout 以匹配子进程指令对 x8 的改写。
    unsafe {
        core::arch::asm!(
            "svc #0",
            "cbnz x0, 1f",
            "mov x0, #0",
            "mov x8, #93",
            "svc #0",
            "1:",
            inout("x0") flags => ret,
            in("x1") stack_top,
            in("x2") 0u64,
            in("x3") 0u64,
            in("x4") 0u64,
            inout("x8") nr => _,
            options(nostack),
        );
    }
    if ret > 0 { Some(ret as i32) } else { None }
}

/// 批量生成并精准回收本次 batch 的子进程（绝不用 waitpid(-1)，避免误收其他子进程）。
fn burn_step(batch: usize, stacks: &mut [BurnStack], out_pids: &mut [i32; BURN_BATCH]) -> usize {
    #[cfg(target_arch = "aarch64")]
    {
        let mut got = 0usize;
        let count = batch.min(BURN_BATCH).min(stacks.len());
        for stack in stacks.iter_mut().take(count) {
            let stack_top = unsafe { stack.0.as_mut_ptr().add(stack.0.len()) };
            match spawn_burn_child(stack_top) {
                Some(pid) => {
                    out_pids[got] = pid;
                    got += 1;
                }
                None => break,
            }
        }
        if got == 0 {
            // 回退路径：clone 失败时退回一次常规 fork_one。
            if let Some(pid) = fork_one() {
                out_pids[0] = pid;
                return 1;
            }
            return 0;
        }
        for &pid in &out_pids[..got] {
            let mut status = 0i32;
            loop {
                let r = unsafe { libc::waitpid(pid, &raw mut status, 0) };
                if r == pid {
                    break;
                }
                if r < 0 {
                    let e = std::io::Error::last_os_error();
                    if e.raw_os_error() != Some(libc::EINTR) {
                        break;
                    }
                }
            }
        }
        got
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = (batch, stacks);
        fork_one().map_or(0, |pid| {
            out_pids[0] = pid;
            1
        })
    }
}

/// 用 batched CLONE_VM 耗号把 pid 计数器推到 [target, ready_hi] 安全窗口内，返回就位时的 PID。
/// 若当前 PID 已落在安全窗口内则直接返回；若已在 target 之下则顺推即可，
/// 不必白白绕满整圈 pid_max。
fn burn_to_window(target: i32, ready_hi: i32, deadline: Duration) -> Option<i32> {
    let max = pid_max();
    // pid_max 异常保护：本机正常情况下恒为 32768。
    if !(1024..=1 << 22).contains(&max) {
        warn!("lifehide: pid_max={max} 异常，拒绝 burn");
        return None;
    }
    let mut stacks = vec![BurnStack([0u8; 4096]); BURN_BATCH];
    let mut pids = [0i32; BURN_BATCH];
    if burn_step(1, &mut stacks, &mut pids) == 0 {
        warn!("lifehide: burn 无法 clone/fork，放弃");
        return None;
    }
    let mut last = pids[0];
    let started = last;
    if (target..=ready_hi).contains(&last) {
        info!("lifehide: burn 当前 pid={last} 已在安全窗口 [{target}, {ready_hi}]，直接就位");
        return Some(last);
    }
    let begin = Instant::now();
    let mut wrapped = last < target;
    let mut n = 0u32;
    let mut batches = 0u32;
    let limit = BURN_MAX.max(
        (max as u32)
            .saturating_add(target as u32 + 4096)
            .min(100_000),
    );
    while n < limit {
        if begin.elapsed() > deadline {
            warn!(
                "lifehide: burn 超时 (forks={n}, last={last}, wrapped={wrapped}, window=[{target},{ready_hi}])"
            );
            return None;
        }
        if batches.is_multiple_of(16) && stop_requested() {
            info!("lifehide: kill switch 出现，中断 burn");
            return None;
        }
        let batch = if wrapped && last.saturating_add(BURN_FINE_MARGIN) >= target {
            1
        } else {
            BURN_BATCH.min((limit - n) as usize)
        };
        let got = burn_step(batch, &mut stacks, &mut pids);
        if got == 0 {
            warn!("lifehide: burn clone/fork 失败 (forks={n})，放弃");
            return None;
        }
        batches += 1;
        for &cur in &pids[..got] {
            n += 1;
            if cur < last {
                wrapped = true;
                debug!("lifehide: burn 检测到回绕 {last} -> {cur} (forks={n})");
            }
            last = cur;
        }
        if wrapped && last >= target {
            if last <= ready_hi {
                info!(
                    "lifehide: burn 就位 start={started} -> {last} (forks={n}, batches={batches}, pid_max={max}, window=[{target},{ready_hi}], {}ms)",
                    begin.elapsed().as_millis()
                );
                return Some(last);
            }
            // 并发线程顶过了安全窗口上限，等待下一轮回绕
            wrapped = false;
        }
    }
    warn!(
        "lifehide: burn 达上限 limit={limit} 未就位 (last={last}, wrapped={wrapped}, window=[{target},{ready_hi}])"
    );
    None
}

fn burn_to_target() -> bool {
    burn_to_window(TARGET_LAST_PID, READY_PID_HI, BURN_DEADLINE).is_some()
}

// ───────────────────────── 净化 ─────────────────────────

/// 重启主 zygote：优先通过进程内 property_service（skip_svc=false）写 ctl.restart，
/// 避免 burn 之后再 fork `/system/bin/setprop` 消耗 PID；失败时再回退到外部命令。
fn restart_zygote() -> bool {
    ensure_props();
    let inproc = ResetProp {
        skip_svc: false,
        persistent: false,
        persist_only: false,
        verbose: false,
        show_context: false,
        rebuild: false,
    };
    if inproc.set("ctl.restart", RESTART_SVC).is_ok() {
        info!("lifehide: ctl.restart {RESTART_SVC} 已通过进程内 property_service 发出");
        return true;
    }
    let ok = std::process::Command::new("/system/bin/setprop")
        .args(["ctl.restart", RESTART_SVC])
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        info!("lifehide: ctl.restart {RESTART_SVC} 已发出 (fallback setprop)");
    } else {
        warn!("lifehide: ctl.restart {RESTART_SVC} 失败");
    }
    ok
}

/// 供 `soft_reboot` 在 `stop` + `post-fs-data` 完成之后、`start` 拉起系统服务之前调用：
/// 仅做纯 PID 预耗号（推入 [PRE_START_TARGET_PID, PRE_START_READY_HI]），不发任何 ctl.restart。
/// 这样随后的 `start` 一次性拉起 64 位与 32 位 zygote 时直接拿到小号 Clean PID：
/// - 不再向刚启动的 zygote64 发 SIGKILL(9)，彻底避免 zn-daemon 触发防变砖降级 (memory_type=1->0)；
/// - 64 位与 32 位 zygote 同步经由完整 stop->start 重启，不残留双份 zn-companion64。
pub fn burn_before_start() -> Option<i32> {
    if stop_requested() {
        debug!("lifehide: kill switch present, pre-start burn 跳过");
        return None;
    }
    ensure_props();
    if !ksu_ready() {
        warn!("lifehide: KernelSU 未就绪，pre-start burn 跳过");
        return None;
    }
    burn_to_window(
        PRE_START_TARGET_PID,
        PRE_START_READY_HI,
        PRE_START_BURN_DEADLINE,
    )
}

/// 供 `soft_reboot` 在 `restore_services()` 之后观测新落地的 zygote PID 与洁净状态。
/// 仅记录状态，绝不再发 `ctl.restart zygote`（防止向刚被 zn-daemon 注入的 zygote64 发 SIGKILL）。
pub fn observe_after_soft_reboot() -> String {
    ensure_props();
    let deadline = Instant::now() + Duration::from_secs(3);
    while zygote_pid().is_none() && Instant::now() < deadline {
        if stop_requested() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let state = zygote_state();
    let mut parts = vec![format!("state={state:?}")];
    for svc in ZYGOTE_SVCS {
        parts.push(format!("{svc}={:?}", svc_pid(svc)));
    }
    let summary = parts.join(" ");
    info!("lifehide: soft_reboot observed {summary}");
    summary
}

/// 完整净化：burn → 立刻重启 zygote → 等新 zygote 落地并确认干净。
fn sanitize_once() -> bool {
    let before = zygote_pid();
    info!("lifehide: sanitize start, zygote pid={before:?}");
    if !burn_to_target() {
        warn!("lifehide: burn 未就位，本次不重启 zygote");
        return false;
    }
    // 关键：burn 结束后立刻 setprop，中间不做任何可能 fork 的事。
    if !restart_zygote() {
        return false;
    }
    let deadline = Instant::now() + Duration::from_secs(25);
    let old = before.unwrap_or(-1);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
        if stop_requested() {
            return false;
        }
        if let Some(pid) = zygote_pid()
            && pid != old
            && pid_clean(pid)
        {
            info!("lifehide: sanitize done, zygote pid={pid}");
            let scrub_res =
                crate::soft_reboot_ext::prop_serial_scrub::scrub_soft_reboot_prop_serials();
            info!("lifehide: prop_serial_scrub: {scrub_res:?}");
            return true;
        }
    }
    warn!("lifehide: sanitize 等待超时，zygote pid={:?}", zygote_pid());
    false
}

// ───────────────────────── pidfd 事件源 ─────────────────────────

/// 打开指向 `pid` 的 pidfd。内核 5.3+ 支持，本机 6.18 必然可用。
fn pidfd_open(pid: i32) -> Option<i32> {
    // SAFETY: 纯系统调用，参数是常量，无内存副作用。
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) } as i32;
    if fd < 0 {
        debug!(
            "lifehide: pidfd_open({pid}) failed: {}",
            std::io::Error::last_os_error()
        );
        return None;
    }
    Some(fd)
}

/// 建立 inotify 监听 `/data/adb/ksu` 目录，用于“kill switch 被创建”这个事件。
/// 目录可能不存在，失败就返回 None（退回纯 pidfd 模式）。
fn watch_killswitch() -> Option<i32> {
    let dir = std::ffi::CString::new("/data/adb/ksu").ok()?;
    // SAFETY: inotify_init1 无参数风险；inotify_add_watch 的 path 是有效 C 字符串。
    let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if fd < 0 {
        debug!(
            "lifehide: inotify_init1 failed: {}",
            std::io::Error::last_os_error()
        );
        return None;
    }
    let wd = unsafe {
        libc::inotify_add_watch(
            fd,
            dir.as_ptr(),
            libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE,
        )
    };
    if wd < 0 {
        debug!(
            "lifehide: inotify_add_watch failed: {}",
            std::io::Error::last_os_error()
        );
        unsafe { libc::close(fd) };
        return None;
    }
    Some(fd)
}

/// 把 inotify 里积压的事件全部读掉（非阻塞，直到 EAGAIN 为止）。
fn drain_inotify(fd: i32) {
    let mut buf = [0u8; 1024];
    loop {
        // SAFETY: buf 是本地栈数组，长度准确传入。
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n > 0 {
            continue;
        }
        if n == 0 {
            break;
        }
        let err = std::io::Error::last_os_error().raw_os_error();
        if err == Some(libc::EINTR) {
            continue;
        }
        break;
    }
}

/// 阻塞等 `pid` 这个进程死掉，**真·零唤醒**：
/// 同时 poll `pidfd`（进程死亡）与 `inotify`（kill switch 被创建），
/// 超时设为无限（-1），两个事件都是“来了才醒”。
/// 返回 true = 进程已死；false = 被 kill switch 中断。
fn wait_pid_death(fd: i32) -> bool {
    let ino = watch_killswitch();
    // 必须在建立 inotify 之后再检查一次，关闭「检查与建监听之间创建 kill switch」的竞态窗口。
    if stop_requested() {
        if let Some(i) = ino {
            unsafe { libc::close(i) };
        }
        return false;
    }
    let mut fds = [
        libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            fd: ino.unwrap_or(-1),
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    let nfds: libc::nfds_t = if ino.is_some() { 2 } else { 1 };

    let result = loop {
        // 超时 -1：无限等待，CPU 占用恒为 0，唤醒次数 = 事件次数
        let r = unsafe { libc::poll(fds.as_mut_ptr(), nfds, -1) };
        if r > 0 {
            // kill switch 事件优先
            if fds[1].revents != 0 {
                if let Some(i) = ino {
                    drain_inotify(i);
                }
                if stop_requested() {
                    break false;
                }
                // 不是 kill switch（其他文件被创建），继续等
                fds[1].revents = 0;
                continue;
            }
            // pidfd 可读 = 进程已退出
            if fds[0].revents != 0 {
                break true;
            }
            continue;
        }
        if r < 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EINTR) {
                // 被信号打断：顺手查一次 kill switch
                if stop_requested() {
                    break false;
                }
                continue;
            }
            debug!("lifehide: poll failed: {e}");
            break true;
        }
    };

    if let Some(i) = ino {
        // SAFETY: i 由 watch_killswitch 创建，所有权在此。
        unsafe { libc::close(i) };
    }
    result
}

/// 阻塞等到「当前主 zygote 死掉」。返回被监听的 pid（便于核对）。
/// 若被 kill switch 中断则返回 None；绝不在已稳定运行的桌面上因脏号反复连环强杀。
fn wait_zygote_death() -> Option<i32> {
    loop {
        if stop_requested() {
            return None;
        }
        let Some(pid) = zygote_pid() else {
            // zygote 不在（重启空窗），等它出现
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };
        let Some(fd) = pidfd_open(pid) else {
            // pidfd 不可用或进程刚退出：短暂退让后重查
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        debug!("lifehide: 监听 zygote pid={pid} via pidfd={fd}");
        let died = wait_pid_death(fd);
        // SAFETY: fd 由本函数创建，所有权在此，必须关闭。
        unsafe { libc::close(fd) };
        if died {
            info!("lifehide: zygote pid={pid} 已退出");
            return Some(pid);
        }
        // 被 kill switch 中断
        return None;
    }
}

// ───────────────────────── 守护主循环 ─────────────────────────

/// 常驻守护：pidfd 事件驱动，零轮询。
fn watcher_loop() {
    ensure_props();
    if !props_ready() {
        warn!("lifehide: sys_prop init failed, watcher disabled");
        return;
    }
    info!("lifehide: watcher started (pidfd event-driven)");

    let mut actions = 0u32;
    // 用 Option<Instant> 代替 `Instant::now() - ACTION_COOLDOWN`：
    // Linux 下 CLOCK_MONOTONIC 开机从 0 计起，开机不足 45s 做减法会直接 panic。
    let mut last_action: Option<Instant> = None;

    // 首次进入时做一次机会性净化（只在脏且未软重启时动手）
    if zygote_state() == ZState::Dirty
        && ksu_ready()
        && !soft_reboot_in_progress()
        && actions < ACTION_BUDGET
    {
        actions += 1;
        last_action = Some(Instant::now());
        let _ = sanitize_once();
    }

    loop {
        if stop_requested() {
            info!("lifehide: kill switch present, watcher exits");
            return;
        }

        // 1. 阻塞等主 zygote 死掉（零耗电，只在真实退出时触发）
        let Some(dead_pid) = wait_zygote_death() else {
            if stop_requested() {
                info!("lifehide: kill switch, watcher exits");
                return;
            }
            continue;
        };
        if soft_reboot_in_progress() {
            info!("lifehide: soft_reboot 正在进行（由 soft_reboot 过程内净化），watcher 跳过本次");
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        info!("lifehide: 检测到 zygote({dead_pid}) 退出，准备净化");

        // 2. 等新 zygote 落地
        let mut new_pid = None;
        let mut aborted_by_soft_reboot = false;
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if stop_requested() {
                return;
            }
            if soft_reboot_in_progress() {
                aborted_by_soft_reboot = true;
                break;
            }
            if let Some(p) = zygote_pid()
                && p != dead_pid
            {
                new_pid = Some(p);
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        if aborted_by_soft_reboot {
            info!("lifehide: 等待新 zygote 期间检测到 soft_reboot，交由 soft_reboot 过程内净化");
            continue;
        }
        let Some(np) = new_pid else {
            warn!("lifehide: 新 zygote 未出现，跳过本次");
            continue;
        };
        info!("lifehide: 新 zygote pid={np}");

        // 3. 判脏决定是否净化
        if pid_clean(np) {
            debug!("lifehide: 新 zygote pid={np} 已干净，不动手");
            continue;
        }
        if !ksu_ready() {
            debug!("lifehide: KernelSU 未就绪，跳过");
            continue;
        }
        if soft_reboot_in_progress() {
            info!("lifehide: 检测到 soft_reboot 正在进行，交由 soft_reboot 过程内处理");
            continue;
        }
        if actions >= ACTION_BUDGET {
            warn!("lifehide: 生命周期预算用尽({ACTION_BUDGET})，本次不净化");
            continue;
        }
        // 冷却中不要丢弃事件，而是等冷却结束再干；否则脏状态会一直留着。
        let wait = last_action.map_or(Duration::ZERO, |t| {
            ACTION_COOLDOWN.saturating_sub(t.elapsed())
        });
        if !wait.is_zero() {
            info!("lifehide: 冷却中，等 {}s 后再净化", wait.as_secs());
            std::thread::sleep(wait);
            if stop_requested() {
                return;
            }
            if soft_reboot_in_progress() {
                info!("lifehide: 冷却结束但 soft_reboot 正在进行，放弃本次");
                continue;
            }
            // 冷却期间 zygote 可能又被换掉了，重新确认一次。
            let cur = zygote_pid();
            if cur.is_none_or(|p| p != np) {
                info!("lifehide: 冷却期间 zygote 又变了(cur={cur:?})，重新监听");
                last_action = None;
                continue;
            }
        }

        actions += 1;
        last_action = Some(Instant::now());
        info!("lifehide: 开始净化 (第 {actions}/{ACTION_BUDGET} 次)");
        let _ = sanitize_once();
    }
}

pub fn props_ready() -> bool {
    ensure_props();
    // init 成功后 sys_prop 内部已有 api 表，这里用一次无害读取确认可用。
    resetprop().get("ro.build.version.sdk").is_some()
}

fn ksu_ready() -> bool {
    crate::ksucalls::get_version() > 0
}

// ───────────────────────── 对外入口 ─────────────────────────

/// 拉起守护进程（幂等）。已在跑就直接返回。
pub fn spawn_watcher(reason: &str) {
    if stop_requested() {
        debug!("lifehide: kill switch 存在，不拉起守护 ({reason})");
        return;
    }
    if watcher_alive() {
        debug!("lifehide: watcher already running ({reason})");
        return;
    }
    match crate::utils::create_daemon_with(true, || {
        switch_mnt_ns_for_watcher();
        Ok(())
    }) {
        Ok(true) => {
            let Some(guard) = WatcherGuard::acquire() else {
                debug!("lifehide: watcher lock already held by peer ({reason})");
                return;
            };
            info!("lifehide: watcher pid={} spawned from {reason}", guard.pid);
            watcher_loop();
            drop(guard);
        }
        Ok(false) => {
            debug!("lifehide: spawn_watcher: 父进程分支，子进程已接管 ({reason})");
        }
        Err(e) => {
            warn!("lifehide: failed to daemonize watcher: {e:#}");
        }
    }
}

/// 同步执行一次净化，不 fork 守护。用于 late-load / CLI 这种一次性入口。
pub fn run_once(reason: &str) -> bool {
    if stop_requested() {
        debug!("lifehide: kill switch present, run_once 跳过 ({reason})");
        return false;
    }
    ensure_props();
    if !props_ready() {
        debug!("lifehide: sys_prop 未就绪，run_once 跳过 ({reason})");
        return false;
    }
    let mut ready = false;
    for _ in 0..20 {
        if ksu_ready() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if !ready {
        debug!("lifehide: KernelSU 未就绪，run_once 跳过 ({reason})");
        return false;
    }
    match zygote_state() {
        ZState::Clean => {
            info!("lifehide: pid 已干净，run_once 不动手 ({reason})");
            false
        }
        ZState::Absent => {
            debug!("lifehide: 没有 zygote，run_once 不动手 ({reason})");
            false
        }
        ZState::Dirty => {
            info!("lifehide: run_once 触发净化 ({reason})");
            sanitize_once()
        }
    }
}

struct WatcherGuard {
    pid: u32,
    _lock: File,
}

impl WatcherGuard {
    fn acquire() -> Option<Self> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(WATCHER_LOCK)
            .ok()?;
        if file.try_lock().is_err() {
            return None;
        }
        let pid = std::process::id();
        let _ = file.set_len(0);
        let _ = file.rewind();
        let _ = write!(file, "{pid}");
        let _ = file.flush();
        Some(Self { pid, _lock: file })
    }
}

impl Drop for WatcherGuard {
    fn drop(&mut self) {
        if let Ok(s) = std::fs::read_to_string(WATCHER_LOCK)
            && s.trim() == self.pid.to_string()
        {
            let _ = std::fs::remove_file(WATCHER_LOCK);
        }
    }
}

/// 守护是否活着。带 pid 复用防护：comm 必须对得上。
fn watcher_alive() -> bool {
    let Ok(s) = std::fs::read_to_string(WATCHER_LOCK) else {
        return false;
    };
    let Ok(pid) = s.trim().parse::<i32>() else {
        let _ = std::fs::remove_file(WATCHER_LOCK);
        return false;
    };
    if !pid_alive(pid) {
        let _ = std::fs::remove_file(WATCHER_LOCK);
        return false;
    }
    match read_comm(pid) {
        // 从 APK 内 libksud.so 执行时 comm 是 "libksud.so"；
        // 从 /data/adb/ksud 执行是 "ksud"；测试二进制是 "ksud-v2"。
        Some(comm) if comm == "ksud" || comm == "libksud.so" || comm.starts_with("ksud") => true,
        Some(comm) => {
            debug!("lifehide: lock pid {pid} 被 '{comm}' 复用，清锁");
            let _ = std::fs::remove_file(WATCHER_LOCK);
            false
        }
        None => {
            let _ = std::fs::remove_file(WATCHER_LOCK);
            false
        }
    }
}

fn switch_mnt_ns_for_watcher() {
    if let Err(e) = crate::utils::switch_mnt_ns(1) {
        debug!("lifehide: switch_mnt_ns(1) failed: {e:#}");
    }
}

/// 保留给 soft-reboot 路径的兼容函数。本机无 ns_last_pid，改为一次性净化。
#[allow(dead_code)]
pub fn preload(reason: &str) {
    info!("lifehide: preload -> run_once ({reason})");
    let _ = run_once(reason);
}

/// 写入紧急开关，让 watcher 下一轮检查时自行退出。
///
/// KILL_SWITCH 本身是私有的，CLI 不该直接拼路径：路径一旦改动，
/// 手工 `rm` 的地方就会静默失效。这里提供一个唯一入口。
pub fn request_stop() -> std::io::Result<()> {
    std::fs::write(KILL_SWITCH, b"")
}

/// 诊断入口：打印当前 pid 状态与守护状态。
pub fn diag() -> String {
    use std::fmt::Write as _;

    ensure_props();
    let mut out = String::new();
    let _ = writeln!(out, "pid_max: {}", pid_max());
    for svc in ZYGOTE_SVCS {
        let _ = writeln!(
            out,
            "{svc}: svc={} pid={:?} alive={}",
            resetprop()
                .get(&format!("init.svc.{svc}"))
                .unwrap_or_default(),
            svc_pid(svc),
            svc_pid(svc).is_some_and(pid_alive)
        );
    }
    let _ = writeln!(out, "state: {:?}", zygote_state());
    match std::fs::read_to_string(WATCHER_LOCK) {
        Ok(s) => {
            let pid: i32 = s.trim().parse().unwrap_or(-1);
            let alive = pid_alive(pid);
            let comm = read_comm(pid).unwrap_or_else(|| "-".into());
            let wchan = std::fs::read_to_string(format!("/proc/{pid}/wchan"))
                .unwrap_or_else(|_| "-".into());
            let _ = writeln!(
                out,
                "lock: {pid} alive={alive} comm={comm} wchan={}",
                wchan.trim()
            );
        }
        Err(_) => out.push_str("lock: NOLOCK\n"),
    }
    let _ = writeln!(
        out,
        "killswitch: {}",
        if stop_requested() { "PRESENT" } else { "none" }
    );
    out
}
