//!
//! Read-only inspection: module metadata and raw kernel image status.

use crate::arch::{detect_arch, detect_backend, is_arch_supported};
use crate::error::{Error, Result};
use crate::kernel::contract::{BANNER_PREFIX, release_token_is_version};
use crate::payload::capsule::CapsuleModuleView;
use crate::types::{Arch, KernelStatus, ModuleInfo, ModuleSelectorCandidate};

/// Resolve a module selector (`#index`, `index`, `.modinfo name=`, or
/// `file_stem`) to a 0-based index in `candidates`.
pub fn resolve_module_selector(
    candidates: &[ModuleSelectorCandidate<'_>],
    selector: &str,
) -> Result<usize> {
    if selector.is_empty() {
        return Err(Error::Other(anyhow::anyhow!(
            "module selector must not be empty"
        )));
    }
    if let Some(rest) = selector.strip_prefix('#') {
        if rest.is_empty() || !rest.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Error::Other(anyhow::anyhow!(
                "invalid module index selector '{selector}'"
            )));
        }
        let index: usize = rest.parse().map_err(|_| {
            Error::Other(anyhow::anyhow!(
                "invalid module index selector '{selector}'"
            ))
        })?;
        if index >= candidates.len() {
            return Err(Error::Other(anyhow::anyhow!(
                "module selector '{selector}' is out of range ({} modules)",
                candidates.len()
            )));
        }
        return Ok(index);
    }
    if selector.bytes().all(|byte| byte.is_ascii_digit()) {
        let index: usize = selector.parse().map_err(|_| {
            Error::Other(anyhow::anyhow!(
                "invalid module index selector '{selector}'"
            ))
        })?;
        if index >= candidates.len() {
            return Err(Error::Other(anyhow::anyhow!(
                "module selector '{selector}' is out of range ({} modules)",
                candidates.len()
            )));
        }
        return Ok(index);
    }

    let mut matches = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if candidate.name == Some(selector) || candidate.file_stem == Some(selector) {
            matches.push(index);
        }
    }
    match matches.as_slice() {
        [] => Err(Error::Other(anyhow::anyhow!(
            "module selector '{selector}' did not match any module"
        ))),
        [index] => Ok(*index),
        _ => Err(Error::Other(anyhow::anyhow!(
            "module selector '{selector}' is ambiguous (matches indices {matches:?}); use a 0-based index or #index"
        ))),
    }
}

/// Read metadata from a kernel module `.ko` without patching anything.
pub fn inspect_module(ko_bytes: &[u8]) -> Result<ModuleInfo> {
    let machine = module_elf_machine(ko_bytes)
        .ok_or_else(|| Error::InvalidModule("not a little-endian ELF64 object".to_owned()))?;
    let name = crate::payload::modinfo::read_module_name(ko_bytes)
        .ok_or_else(|| Error::InvalidModule("module has no .modinfo name= entry".to_owned()))?;
    let vermagic = crate::payload::modinfo::module_vermagic(ko_bytes, machine)
        .ok()
        .flatten();
    let depends = parse_module_depends(ko_bytes);
    Ok(ModuleInfo {
        name,
        vermagic,
        depends,
        arch: Arch::from_elf_machine(machine),
    })
}

/// Inspect a raw kernel image: architecture, injection status and capsule data.
pub fn inspect(kernel: &[u8]) -> Result<KernelStatus> {
    let arch = detect_arch(kernel).ok_or(Error::UnrecognizedKernel)?;
    if !is_arch_supported(arch) {
        return Ok(KernelStatus::unsupported(arch));
    }
    let backend = detect_backend(kernel).map_err(|_| Error::UnrecognizedKernel)?;
    let desc = backend.descriptor();
    let unpacked = backend.unpack(kernel)?;
    let kernel_banner = linux_banner_line(&unpacked.content);
    let kernel_release = linux_banner_release(&unpacked.content);
    let Some((patched, view)) = crate::payload::restore_record::open_injection_with_capsule(
        &unpacked.content,
        desc.e_machine,
    )?
    else {
        return Ok(KernelStatus::clean(arch, kernel_release, kernel_banner));
    };

    let modules = view
        .modules
        .iter()
        .filter_map(|entry| module_info_from_capsule(&unpacked.content, entry))
        .collect();

    Ok(KernelStatus {
        arch,
        arch_supported: true,
        patched: true,
        capsule_version: Some(view.version),
        restore_version: Some(crate::payload::restore_record::RESTORE_VERSION),
        modules,
        restorable: !patched.record.sites.is_empty(),
        kernel_release,
        kernel_banner,
        capsule_offset: Some(patched.capsule_offset),
        capsule_size: Some(patched.capsule_size),
    })
}

pub(crate) fn module_elf_machine(module: &[u8]) -> Option<u16> {
    if module.len() >= 20 && module.starts_with(b"\x7fELF") && module[4] == 2 && module[5] == 1 {
        Some(u16::from_le_bytes([module[18], module[19]]))
    } else {
        None
    }
}

fn parse_module_depends(ko_bytes: &[u8]) -> Vec<String> {
    crate::payload::modinfo::read_module_field(ko_bytes, "depends")
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn module_info_from_capsule(content: &[u8], entry: &CapsuleModuleView) -> Option<ModuleInfo> {
    let bytes =
        content.get(entry.module_offset..entry.module_offset.checked_add(entry.module_size)?)?;
    let name = crate::payload::modinfo::read_module_name(bytes).unwrap_or_default();
    let machine = module_elf_machine(bytes);
    let vermagic = machine.and_then(|machine| {
        crate::payload::modinfo::module_vermagic(bytes, machine)
            .ok()
            .flatten()
    });
    let depends = parse_module_depends(bytes);
    Some(ModuleInfo {
        name,
        vermagic,
        depends,
        arch: machine.and_then(Arch::from_elf_machine),
    })
}

/// The full `linux_banner` line (minus the `Linux version ` prefix), read
/// from the decompressed kernel image.
///
/// The image usually contains several `"Linux version "` occurrences before
/// the real banner: printk/proc format strings such as
/// `"Linux version %s (%s)"` share the prefix. Scan *all* of them and accept
/// the first candidate whose release token starts with
/// `<ascii digits>.<ascii digits>`, so a decoy format string can never shadow
/// the real `UTS_RELEASE`.
pub(crate) fn linux_banner_line(content: &[u8]) -> Option<String> {
    let needle = BANNER_PREFIX.as_bytes();
    let mut search = 0;
    while let Some(relative) = content[search..]
        .windows(needle.len())
        .position(|window| window == needle)
    {
        let position = search + relative;
        let tail = &content[position + needle.len()..];
        let line_end = tail
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(tail.len());
        if line_end > 0 {
            let line = String::from_utf8_lossy(&tail[..line_end]).into_owned();
            if release_token_is_version(&line) {
                return Some(line);
            }
        }
        search = position + 1;
    }
    None
}

pub(crate) fn linux_banner_release(content: &[u8]) -> Option<String> {
    let line = linux_banner_line(content)?;
    let release_end = line.find(' ').unwrap_or(line.len());
    if release_end == 0 {
        return None;
    }
    Some(line[..release_end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::linux_banner_line;

    #[test]
    fn linux_banner_line_skips_decoy_format_string() {
        // The first occurrence is the printk format string decoy; the real
        // banner with a numeric release follows after it.
        let content = b"Linux version %s (%s)\0junk\0Linux version 5.10.276-android12-9\0";
        assert_eq!(
            linux_banner_line(content).as_deref(),
            Some("5.10.276-android12-9")
        );
    }

    #[test]
    fn linux_banner_line_rejects_only_decoys() {
        let content = b"Linux version %s (%s)\0Linux version %s\0";
        assert_eq!(linux_banner_line(content), None);
    }

    #[test]
    fn resolve_module_selector_handles_indices_names_stems_and_errors() {
        use super::super::resolve_module_selector;
        use crate::types::ModuleSelectorCandidate;

        let candidates = [
            ModuleSelectorCandidate {
                name: Some("kernelsu"),
                file_stem: Some("kernelsu_6_12"),
            },
            ModuleSelectorCandidate {
                name: Some("helper"),
                file_stem: Some("helper_mod"),
            },
            ModuleSelectorCandidate {
                name: Some("dup"),
                file_stem: Some("dup_a"),
            },
            ModuleSelectorCandidate {
                name: Some("dup"),
                file_stem: Some("dup_b"),
            },
        ];

        assert_eq!(resolve_module_selector(&candidates, "0").unwrap(), 0);
        assert_eq!(resolve_module_selector(&candidates, "#1").unwrap(), 1);
        assert_eq!(resolve_module_selector(&candidates, "kernelsu").unwrap(), 0);
        assert_eq!(
            resolve_module_selector(&candidates, "kernelsu_6_12").unwrap(),
            0
        );
        assert_eq!(
            resolve_module_selector(&candidates, "helper_mod").unwrap(),
            1
        );
        assert_eq!(resolve_module_selector(&candidates, "dup_b").unwrap(), 3);

        assert!(resolve_module_selector(&candidates, "").is_err());
        assert!(resolve_module_selector(&candidates, "#").is_err());
        assert!(resolve_module_selector(&candidates, "#abc").is_err());
        assert!(resolve_module_selector(&candidates, "4").is_err());
        assert!(resolve_module_selector(&candidates, "#4").is_err());
        assert!(resolve_module_selector(&candidates, "missing").is_err());
        assert!(resolve_module_selector(&candidates, "dup").is_err());
    }

    #[test]
    fn module_info_from_capsule_preserves_unnamed_modules_and_depends() {
        use super::module_info_from_capsule;
        use crate::bytes;
        use crate::payload::capsule;
        use crate::payload::elf;
        use crate::types::{Arch, EM_AARCH64};

        // Build a minimal ELF64 ET_REL with .modinfo containing depends=a,b and no name=.
        let modinfo = b"depends=alpha, beta\0vermagic=6.12.0 SMP\0";
        let shstrtab = b"\0.modinfo\0.shstrtab\0";
        let modinfo_off = 64usize;
        let shstr_off = modinfo_off + modinfo.len();
        let sh_off = (shstr_off + shstrtab.len() + 7) & !7;
        let mut ko = vec![0u8; sh_off + 3 * elf::ELF64_SECTION_SIZE];
        ko[..4].copy_from_slice(b"\x7fELF");
        ko[4] = 2;
        ko[5] = 1;
        ko[6] = 1;
        ko[16..18].copy_from_slice(&elf::ET_REL.to_le_bytes());
        ko[18..20].copy_from_slice(&EM_AARCH64.to_le_bytes());
        bytes::write_u32(&mut ko, 20, 1).unwrap();
        bytes::write_u64(&mut ko, 40, sh_off as u64).unwrap();
        ko[52..54].copy_from_slice(&64u16.to_le_bytes());
        ko[58..60].copy_from_slice(&(elf::ELF64_SECTION_SIZE as u16).to_le_bytes());
        ko[60..62].copy_from_slice(&3u16.to_le_bytes());
        ko[62..64].copy_from_slice(&2u16.to_le_bytes());
        ko[modinfo_off..modinfo_off + modinfo.len()].copy_from_slice(modinfo);
        ko[shstr_off..shstr_off + shstrtab.len()].copy_from_slice(shstrtab);

        let s1 = sh_off + elf::ELF64_SECTION_SIZE;
        bytes::write_u32(&mut ko, s1, 1).unwrap();
        bytes::write_u32(&mut ko, s1 + 4, elf::SHT_PROGBITS).unwrap();
        bytes::write_u64(&mut ko, s1 + 24, modinfo_off as u64).unwrap();
        bytes::write_u64(&mut ko, s1 + 32, modinfo.len() as u64).unwrap();
        bytes::write_u64(&mut ko, s1 + 48, 1).unwrap();

        let s2 = sh_off + 2 * elf::ELF64_SECTION_SIZE;
        bytes::write_u32(&mut ko, s2, 10).unwrap();
        bytes::write_u32(&mut ko, s2 + 4, elf::SHT_STRTAB).unwrap();
        bytes::write_u64(&mut ko, s2 + 24, shstr_off as u64).unwrap();
        bytes::write_u64(&mut ko, s2 + 32, shstrtab.len() as u64).unwrap();
        bytes::write_u64(&mut ko, s2 + 48, 1).unwrap();

        let entry = capsule::CapsuleModuleView {
            module_offset: 0,
            module_size: ko.len(),
            fixup_offset: 0,
            fixup_count: 0,
            args_offset: 0,
            flags: 0,
        };
        let info = module_info_from_capsule(&ko, &entry).expect("should not drop unnamed module");
        assert_eq!(info.name, "");
        assert_eq!(info.depends, vec!["alpha".to_owned(), "beta".to_owned()]);
        assert_eq!(info.arch, Some(Arch::Arm64));
        assert_eq!(info.vermagic.as_deref(), Some("6.12.0 SMP"));
    }
}
