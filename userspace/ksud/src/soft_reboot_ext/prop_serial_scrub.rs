//! Scrub Bionic `prop_info::serial` write counters after soft reboot / zygote restart
//! to eliminate D6 (`policy_timestamp_chronometer` / J7) detection.
//!
//! Bionic `prop_area` layout (128-byte header + `data[]` trie & `prop_info` records):
//! - Header (0x00..0x80): `bytes_used: u32`, `serial: u32`, `magic: 0x504f5250`,
//!   `version: 0xfc6ed0ab`, `reserved[28]: u32`.
//! - `prop_bt` (20-byte header + `name[]`): `namelen`, `prop`, `left`, `right`, `children`.
//!   BST comparison orders by `(len, lexicographical bytes)`.
//! - `prop_info` (at `0x80 + prop`): `serial: AtomicU32`, `value[92]: u8`, `name[]`.
//!   `serial` layout: bits 24..31 = value length, bit 16 = `kLongFlag`, bit 0 = dirty bit,
//!   bits 1..15 (and 17..23) = write counter (`cnt = (serial >> 1) & 0x7fff`).
//!
//! We open the target `/dev/__properties__/*` file with `O_RDWR | O_NOFOLLOW`, `MAP_SHARED`
//! mmap it in place (preserving file mtime/ctime and never touching `prop_area::serial`),
//! and atomically CAS `prop_info::serial` to `old & (0xff00_0000 | (1 << 16))` once the
//! property value has settled and dirty bit is 0.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(target_os = "android")]
use std::os::unix::fs::OpenOptionsExt;

use log::{debug, info, warn};
use memmap2::MmapOptions;

const PROP_DIR: &str = "/dev/__properties__";
const PROP_AREA_HEADER_SIZE: usize = 128;
const PROP_AREA_MAGIC: u32 = 0x504f_5250; // "PROP"
const PROP_AREA_VERSION: u32 = 0xfc6e_d0ab;
const PROP_AREA_MAX_SIZE: usize = 16 * 1024 * 1024;

const TRIE_HEADER_SIZE: usize = 20;
const PROP_INFO_SIZE: usize = 96;
const PROP_VALUE_MAX: usize = 92;
const MAX_TRIE_STEPS: usize = 1024;

const SERIAL_DIRTY_BIT: u32 = 1;
const SERIAL_LONG_FLAG: u32 = 1 << 16;
const SERIAL_KEEP_MASK: u32 = 0xff00_0000 | SERIAL_LONG_FLAG;

const SETTLE_TIMEOUT: Duration = Duration::from_secs(3);
const SETTLE_POLL_INTERVAL: Duration = Duration::from_millis(100);
const POST_SETTLE_DELAY: Duration = Duration::from_millis(150);
const RECHECK_DELAY: Duration = Duration::from_millis(250);
const DIRTY_RETRY_LIMIT: usize = 20;

struct ScrubTarget {
    preferred_area: &'static str,
    name: &'static str,
    expected_value: Option<&'static str>,
}

const SOFT_REBOOT_TARGETS: &[ScrubTarget] = &[
    ScrubTarget {
        preferred_area: "u:object_r:init_service_status_prop:s0",
        name: "init.svc.zygote",
        expected_value: Some("running"),
    },
    ScrubTarget {
        preferred_area: "u:object_r:init_service_status_prop:s0",
        name: "init.svc.zygote_secondary",
        expected_value: None,
    },
    ScrubTarget {
        preferred_area: "u:object_r:init_service_status_prop:s0",
        name: "init.svc.surfaceflinger",
        expected_value: Some("running"),
    },
    ScrubTarget {
        preferred_area: "u:object_r:boot_status_prop:s0",
        name: "sys.boot_completed",
        expected_value: Some("1"),
    },
    ScrubTarget {
        preferred_area: "u:object_r:boot_status_prop:s0",
        name: "dev.bootcomplete",
        expected_value: Some("1"),
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropScrubOutcome {
    Scrubbed { before: u32, after: u32 },
    AlreadyZero { serial: u32 },
    NotFound,
    BusyDirty,
    Error(String),
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ScrubSummary {
    pub settled: bool,
    pub pass1: Vec<(String, PropScrubOutcome)>,
    pub pass2_rescrubbed: Vec<(String, PropScrubOutcome)>,
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

#[inline]
fn cmp_prop_name(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// Validate `prop_area` header and return usable `data[]` byte length (`bytes_used`).
fn validate_prop_area(buf: &[u8]) -> Option<usize> {
    if buf.len() < PROP_AREA_HEADER_SIZE {
        return None;
    }
    let bytes_used = read_u32_le(buf, 0)? as usize;
    let magic = read_u32_le(buf, 8)?;
    let version = read_u32_le(buf, 12)?;
    if magic != PROP_AREA_MAGIC || version != PROP_AREA_VERSION {
        return None;
    }
    let data_cap = buf.len() - PROP_AREA_HEADER_SIZE;
    if bytes_used > data_cap {
        return None;
    }
    Some(data_cap)
}

/// Locate the byte offset (relative to start of `buf`) of `prop_info` for `prop_name`.
fn find_prop_info_offset(buf: &[u8], prop_name: &str) -> Option<usize> {
    let data_cap = validate_prop_area(buf)?;
    let mut current: usize = 0;

    for seg in prop_name.split('.') {
        if seg.is_empty() {
            return None;
        }
        let seg_bytes = seg.as_bytes();
        // Load `children` offset from current trie node (header + current + 16)
        if !current.is_multiple_of(4) || current.checked_add(TRIE_HEADER_SIZE)? > data_cap {
            return None;
        }
        let mut node = read_u32_le(buf, PROP_AREA_HEADER_SIZE + current + 16)? as usize;
        if node == 0 {
            return None;
        }

        let mut steps = 0usize;
        let matched = loop {
            steps += 1;
            if steps > MAX_TRIE_STEPS
                || !node.is_multiple_of(4)
                || node.checked_add(TRIE_HEADER_SIZE)? > data_cap
            {
                return None;
            }
            let base = PROP_AREA_HEADER_SIZE + node;
            let namelen = read_u32_le(buf, base)? as usize;
            let name_start = base + TRIE_HEADER_SIZE;
            let name_end = name_start.checked_add(namelen)?;
            if node.checked_add(TRIE_HEADER_SIZE)?.checked_add(namelen)? > data_cap {
                return None;
            }
            let cur_name = buf.get(name_start..name_end)?;
            match cmp_prop_name(seg_bytes, cur_name) {
                std::cmp::Ordering::Equal => break node,
                std::cmp::Ordering::Less => {
                    let left = read_u32_le(buf, base + 8)? as usize;
                    if left == 0 {
                        return None;
                    }
                    node = left;
                }
                std::cmp::Ordering::Greater => {
                    let right = read_u32_le(buf, base + 12)? as usize;
                    if right == 0 {
                        return None;
                    }
                    node = right;
                }
            }
        };
        current = matched;
    }

    if !current.is_multiple_of(4) || current.checked_add(TRIE_HEADER_SIZE)? > data_cap {
        return None;
    }
    let prop_rel = read_u32_le(buf, PROP_AREA_HEADER_SIZE + current + 4)? as usize;
    if prop_rel == 0
        || !prop_rel.is_multiple_of(4)
        || prop_rel.checked_add(PROP_INFO_SIZE)? > data_cap
    {
        return None;
    }
    Some(PROP_AREA_HEADER_SIZE + prop_rel)
}

/// Read `(serial, Option<short_value_string>)` from a `prop_info` record.
fn read_prop_snapshot(buf: &[u8], info_off: usize) -> Option<(u32, Option<String>)> {
    if !info_off.is_multiple_of(4) || info_off.checked_add(PROP_INFO_SIZE)? > buf.len() {
        return None;
    }
    // SAFETY: `info_off` is 4-byte aligned and in-bounds of `buf` (`MAP_SHARED` or slice).
    #[allow(clippy::cast_ptr_alignment)]
    let atomic = unsafe { &*buf.as_ptr().add(info_off).cast::<AtomicU32>() };
    let serial = atomic.load(Ordering::Acquire);
    if (serial & SERIAL_DIRTY_BIT) != 0 {
        return Some((serial, None));
    }
    if (serial & SERIAL_LONG_FLAG) != 0 {
        return Some((serial, None));
    }
    let vlen = ((serial >> 24) as usize).min(PROP_VALUE_MAX - 1);
    let val_bytes = buf.get(info_off + 4..info_off + 4 + vlen)?;
    let val = String::from_utf8_lossy(val_bytes).into_owned();
    Some((serial, Some(val)))
}

/// Atomically clear the write counter bits of `prop_info::serial` in place.
fn scrub_serial_in_buf(buf: &mut [u8], info_off: usize) -> PropScrubOutcome {
    if !info_off.is_multiple_of(4) || info_off + PROP_INFO_SIZE > buf.len() {
        return PropScrubOutcome::Error(format!("unaligned/oob prop_info offset {info_off}"));
    }
    // SAFETY: `info_off` is 4-byte aligned and strictly within `buf`.
    #[allow(clippy::cast_ptr_alignment)]
    let atomic = unsafe { &*buf.as_ptr().add(info_off).cast::<AtomicU32>() };

    for _ in 0..DIRTY_RETRY_LIMIT {
        let old = atomic.load(Ordering::Acquire);
        if (old & SERIAL_DIRTY_BIT) != 0 {
            thread::sleep(Duration::from_millis(1));
            continue;
        }
        let new = old & SERIAL_KEEP_MASK;
        if new == old {
            return PropScrubOutcome::AlreadyZero { serial: old };
        }
        match atomic.compare_exchange(old, new, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => {
                return PropScrubOutcome::Scrubbed {
                    before: old,
                    after: new,
                };
            }
            Err(_) => thread::sleep(Duration::from_millis(1)),
        }
    }
    PropScrubOutcome::BusyDirty
}

fn open_prop_area_ro(path: &Path) -> Option<memmap2::Mmap> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "android")]
    opts.custom_flags(libc::O_NOFOLLOW);
    let file = opts.open(path).ok()?;
    let len = file.metadata().ok()?.len() as usize;
    if !(PROP_AREA_HEADER_SIZE..=PROP_AREA_MAX_SIZE).contains(&len) {
        return None;
    }
    // SAFETY: read-only mapping of Bionic prop_area; header & offsets are validated before access.
    let mmap = unsafe { MmapOptions::new().len(len).map(&file).ok()? };
    validate_prop_area(&mmap)?;
    Some(mmap)
}

fn open_prop_area_rw(path: &Path) -> std::io::Result<memmap2::MmapMut> {
    let mut opts = OpenOptions::new();
    opts.read(true).write(true);
    #[cfg(target_os = "android")]
    opts.custom_flags(libc::O_NOFOLLOW);
    let file = opts.open(path)?;
    let len = file.metadata()?.len() as usize;
    if !(PROP_AREA_HEADER_SIZE..=PROP_AREA_MAX_SIZE).contains(&len) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("unexpected prop_area size {len}"),
        ));
    }
    // SAFETY: MAP_SHARED read-write mapping of Bionic prop_area; we only perform aligned
    // AtomicU32 CAS on validated `prop_info::serial` offsets without changing file size/mtime.
    let mmap = unsafe { MmapOptions::new().len(len).map_mut(&file)? };
    if validate_prop_area(&mmap).is_none() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid prop_area header",
        ));
    }
    Ok(mmap)
}

/// Find the prop_area file containing `target.name`: try `preferred_area` first,
/// then scan `/dev/__properties__/` as fallback for differing ROM context mappings.
fn locate_prop_area(prop_dir: &Path, target: &ScrubTarget) -> Option<(PathBuf, usize)> {
    let preferred = prop_dir.join(target.preferred_area);
    if let Some(mmap) = open_prop_area_ro(&preferred)
        && let Some(off) = find_prop_info_offset(&mmap, target.name)
    {
        return Some((preferred, off));
    }

    let entries = fs::read_dir(prop_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path == preferred {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if fname == "property_info" || fname == "properties_serial" {
            continue;
        }
        if let Some(mmap) = open_prop_area_ro(&path)
            && let Some(off) = find_prop_info_offset(&mmap, target.name)
        {
            return Some((path, off));
        }
    }
    None
}

/// Wait briefly until key properties (`sys.boot_completed=1`, `init.svc.zygote=running`,
/// `init.svc.surfaceflinger=running`, `dev.bootcomplete=1`) have settled with dirty bit clear.
fn wait_for_targets_settled(prop_dir: &Path, targets: &[ScrubTarget], timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let mut all_ok = true;
        for target in targets {
            let Some(expected) = target.expected_value else {
                continue;
            };
            let Some((path, off)) = locate_prop_area(prop_dir, target) else {
                // Optional property (e.g. dev.bootcomplete on some builds) does not block.
                if target.name == "sys.boot_completed" || target.name == "init.svc.zygote" {
                    all_ok = false;
                }
                continue;
            };
            let settled = open_prop_area_ro(&path)
                .and_then(|m| read_prop_snapshot(&m, off))
                .is_some_and(|(serial, val)| {
                    (serial & SERIAL_DIRTY_BIT) == 0 && val.as_deref() == Some(expected)
                });
            if !settled {
                all_ok = false;
                break;
            }
        }
        if all_ok {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(SETTLE_POLL_INTERVAL);
    }
}

fn run_scrub_pass(prop_dir: &Path, targets: &[ScrubTarget]) -> Vec<(String, PropScrubOutcome)> {
    // Resolve each target to its prop_area path so each file is mapped once per pass.
    let mut located: Vec<(&ScrubTarget, Option<PathBuf>)> = Vec::with_capacity(targets.len());
    let mut unique_paths: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for t in targets {
        let path = locate_prop_area(prop_dir, t).map(|(p, _)| p);
        if let Some(ref p) = path
            && seen.insert(p.clone())
        {
            unique_paths.push(p.clone());
        }
        located.push((t, path));
    }

    // Open each distinct prop_area RW once and scrub all targets inside it.
    let mut outcomes: Vec<Option<PropScrubOutcome>> = vec![None; targets.len()];
    for path in unique_paths {
        match open_prop_area_rw(&path) {
            Ok(mut mmap) => {
                for (idx, (target, p_opt)) in located.iter().enumerate() {
                    if p_opt.as_ref() != Some(&path) {
                        continue;
                    }
                    let outcome = find_prop_info_offset(&mmap, target.name)
                        .map_or(PropScrubOutcome::NotFound, |off| {
                            scrub_serial_in_buf(&mut mmap, off)
                        });
                    outcomes[idx] = Some(outcome);
                }
            }
            Err(err) => {
                let msg = format!("open/mmap {} failed: {err}", path.display());
                warn!("prop_serial_scrub: {msg}");
                for (idx, (_, p_opt)) in located.iter().enumerate() {
                    if p_opt.as_ref() == Some(&path) {
                        outcomes[idx] = Some(PropScrubOutcome::Error(msg.clone()));
                    }
                }
            }
        }
    }

    targets
        .iter()
        .enumerate()
        .map(|(idx, t)| {
            let outcome = outcomes[idx].take().unwrap_or(PropScrubOutcome::NotFound);
            (t.name.to_string(), outcome)
        })
        .collect()
}

/// Public entry point called after `soft_reboot_v2` `on_boot_completed` and after
/// `lifehide` watcher finishes `ctl.restart zygote`.
pub fn scrub_soft_reboot_prop_serials() -> ScrubSummary {
    let prop_dir = Path::new(PROP_DIR);
    let settled = wait_for_targets_settled(prop_dir, SOFT_REBOOT_TARGETS, SETTLE_TIMEOUT);
    thread::sleep(POST_SETTLE_DELAY);

    let pass1 = run_scrub_pass(prop_dir, SOFT_REBOOT_TARGETS);
    debug!("prop_serial_scrub pass1 (settled={settled}): {pass1:?}");

    // Late-write safety pass: catch any trailing init update shortly after boot_completed.
    thread::sleep(RECHECK_DELAY);
    let pass2_all = run_scrub_pass(prop_dir, SOFT_REBOOT_TARGETS);
    let pass2_rescrubbed: Vec<(String, PropScrubOutcome)> = pass2_all
        .into_iter()
        .filter(|(_, outcome)| {
            !matches!(
                outcome,
                PropScrubOutcome::AlreadyZero { .. } | PropScrubOutcome::NotFound
            )
        })
        .collect();

    let summary = ScrubSummary {
        settled,
        pass1,
        pass2_rescrubbed,
    };
    info!("prop_serial_scrub: {summary:?}");
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_u32_le(buf: &mut [u8], off: usize, val: u32) {
        buf[off..off + 4].copy_from_slice(&val.to_le_bytes());
    }

    struct MockPropArea {
        buf: Vec<u8>,
        used: usize,
    }

    impl MockPropArea {
        fn new(size: usize) -> Self {
            let mut buf = vec![0u8; size];
            let initial_used = TRIE_HEADER_SIZE + PROP_VALUE_MAX;
            write_u32_le(&mut buf, 0, initial_used as u32);
            write_u32_le(&mut buf, 4, 0);
            write_u32_le(&mut buf, 8, PROP_AREA_MAGIC);
            write_u32_le(&mut buf, 12, PROP_AREA_VERSION);
            Self {
                buf,
                used: initial_used,
            }
        }

        fn alloc(&mut self, len: usize) -> usize {
            let aligned = (len + 3) & !3;
            let off = self.used;
            self.used += aligned;
            write_u32_le(&mut self.buf, 0, self.used as u32);
            off
        }

        fn new_trie_node(&mut self, seg: &str) -> usize {
            let bytes = seg.as_bytes();
            let off = self.alloc(TRIE_HEADER_SIZE + bytes.len() + 1);
            let base = PROP_AREA_HEADER_SIZE + off;
            write_u32_le(&mut self.buf, base, bytes.len() as u32);
            self.buf[base + TRIE_HEADER_SIZE..base + TRIE_HEADER_SIZE + bytes.len()]
                .copy_from_slice(bytes);
            off
        }

        fn insert(&mut self, name: &str, value: &str, serial: u32) -> usize {
            let mut current = 0usize;
            for seg in name.split('.') {
                let child_off =
                    read_u32_le(&self.buf, PROP_AREA_HEADER_SIZE + current + 16).unwrap() as usize;
                let next = if child_off == 0 {
                    let n = self.new_trie_node(seg);
                    write_u32_le(
                        &mut self.buf,
                        PROP_AREA_HEADER_SIZE + current + 16,
                        n as u32,
                    );
                    n
                } else {
                    let mut node = child_off;
                    loop {
                        let base = PROP_AREA_HEADER_SIZE + node;
                        let nlen = read_u32_le(&self.buf, base).unwrap() as usize;
                        let cur_name = self.buf
                            [base + TRIE_HEADER_SIZE..base + TRIE_HEADER_SIZE + nlen]
                            .to_vec();
                        match cmp_prop_name(seg.as_bytes(), &cur_name) {
                            std::cmp::Ordering::Equal => break node,
                            std::cmp::Ordering::Less => {
                                let left = read_u32_le(&self.buf, base + 8).unwrap() as usize;
                                if left == 0 {
                                    let n = self.new_trie_node(seg);
                                    write_u32_le(&mut self.buf, base + 8, n as u32);
                                    break n;
                                }
                                node = left;
                            }
                            std::cmp::Ordering::Greater => {
                                let right = read_u32_le(&self.buf, base + 12).unwrap() as usize;
                                if right == 0 {
                                    let n = self.new_trie_node(seg);
                                    write_u32_le(&mut self.buf, base + 12, n as u32);
                                    break n;
                                }
                                node = right;
                            }
                        }
                    }
                };
                current = next;
            }
            let name_bytes = name.as_bytes();
            let prop_off = self.alloc(PROP_INFO_SIZE + name_bytes.len() + 1);
            let pbase = PROP_AREA_HEADER_SIZE + prop_off;
            write_u32_le(&mut self.buf, pbase, serial);
            let vbytes = value.as_bytes();
            self.buf[pbase + 4..pbase + 4 + vbytes.len()].copy_from_slice(vbytes);
            self.buf[pbase + PROP_INFO_SIZE..pbase + PROP_INFO_SIZE + name_bytes.len()]
                .copy_from_slice(name_bytes);
            write_u32_le(
                &mut self.buf,
                PROP_AREA_HEADER_SIZE + current + 4,
                prop_off as u32,
            );
            pbase
        }
    }

    #[test]
    fn scrub_resets_counter_and_preserves_length_and_long_flag() {
        let mut area = MockPropArea::new(262_144);
        let z_off = area.insert("init.svc.zygote", "running", 0x0700_0006);
        let sf_off = area.insert("init.svc.surfaceflinger", "running", 0x0700_0006);
        let st_off = area.insert("init.svc.statsd", "running", 0x0700_0000);
        let lg_off = area.insert("init.svc.longtest", "x", 0x0101_000a);

        assert_eq!(
            find_prop_info_offset(&area.buf, "init.svc.zygote"),
            Some(z_off)
        );
        assert_eq!(
            find_prop_info_offset(&area.buf, "init.svc.surfaceflinger"),
            Some(sf_off)
        );
        assert_eq!(
            find_prop_info_offset(&area.buf, "init.svc.statsd"),
            Some(st_off)
        );
        assert_eq!(find_prop_info_offset(&area.buf, "init.svc.missing"), None);

        let (ser, val) = read_prop_snapshot(&area.buf, z_off).unwrap();
        assert_eq!(ser, 0x0700_0006);
        assert_eq!(val.as_deref(), Some("running"));

        assert_eq!(
            scrub_serial_in_buf(&mut area.buf, z_off),
            PropScrubOutcome::Scrubbed {
                before: 0x0700_0006,
                after: 0x0700_0000
            }
        );
        assert_eq!(
            scrub_serial_in_buf(&mut area.buf, z_off),
            PropScrubOutcome::AlreadyZero {
                serial: 0x0700_0000
            }
        );
        assert_eq!(
            scrub_serial_in_buf(&mut area.buf, st_off),
            PropScrubOutcome::AlreadyZero {
                serial: 0x0700_0000
            }
        );
        assert_eq!(
            scrub_serial_in_buf(&mut area.buf, lg_off),
            PropScrubOutcome::Scrubbed {
                before: 0x0101_000a,
                after: 0x0101_0000
            }
        );
        // Area header serial must remain untouched
        assert_eq!(read_u32_le(&area.buf, 4), Some(0));
    }

    #[test]
    fn scrub_end_to_end_files_and_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let mut svc_area = MockPropArea::new(262_144);
        svc_area.insert("init.svc.zygote", "running", 0x0700_0006);
        svc_area.insert("init.svc.surfaceflinger", "running", 0x0700_0006);
        fs::write(
            dir.path().join("u:object_r:init_service_status_prop:s0"),
            &svc_area.buf,
        )
        .unwrap();

        let mut boot_area = MockPropArea::new(262_144);
        boot_area.insert("sys.boot_completed", "1", 0x0100_0002);
        boot_area.insert("dev.bootcomplete", "1", 0x0100_0002);
        // Put in an alternate area filename to exercise fallback scanning
        fs::write(
            dir.path().join("u:object_r:alt_boot_prop:s0"),
            &boot_area.buf,
        )
        .unwrap();

        assert!(wait_for_targets_settled(
            dir.path(),
            SOFT_REBOOT_TARGETS,
            Duration::from_millis(200)
        ));
        let res = run_scrub_pass(dir.path(), SOFT_REBOOT_TARGETS);
        assert_eq!(
            res[0],
            (
                "init.svc.zygote".into(),
                PropScrubOutcome::Scrubbed {
                    before: 0x0700_0006,
                    after: 0x0700_0000
                }
            )
        );
        assert_eq!(
            res[1],
            (
                "init.svc.zygote_secondary".into(),
                PropScrubOutcome::NotFound
            )
        );
        assert_eq!(
            res[2],
            (
                "init.svc.surfaceflinger".into(),
                PropScrubOutcome::Scrubbed {
                    before: 0x0700_0006,
                    after: 0x0700_0000
                }
            )
        );
        assert_eq!(
            res[3],
            (
                "sys.boot_completed".into(),
                PropScrubOutcome::Scrubbed {
                    before: 0x0100_0002,
                    after: 0x0100_0000
                }
            )
        );
        assert_eq!(
            res[4],
            (
                "dev.bootcomplete".into(),
                PropScrubOutcome::Scrubbed {
                    before: 0x0100_0002,
                    after: 0x0100_0000
                }
            )
        );

        // Second pass must be idempotent AlreadyZero
        let res2 = run_scrub_pass(dir.path(), SOFT_REBOOT_TARGETS);
        assert_eq!(
            res2[0].1,
            PropScrubOutcome::AlreadyZero {
                serial: 0x0700_0000
            }
        );
        assert_eq!(
            res2[3].1,
            PropScrubOutcome::AlreadyZero {
                serial: 0x0100_0000
            }
        );
    }
}
