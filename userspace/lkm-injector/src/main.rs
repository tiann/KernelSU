//!
//! Standalone command-line front end for the LKM injector.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use lkm_injector::{
    Arch, ModuleInput, ModuleSelectorCandidate, PatchOptions, inspect, inspect_module, patch,
    resolve_module_selector, restore, supported_arches, verify,
};

#[derive(Parser)]
#[command(
    name = "lkm-injector",
    about = "Inject KernelSU LKM capsules into raw kernel images (Image / bzImage)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the architectures this build can patch.
    Arches,
    /// Inspect a raw kernel image.
    Inspect {
        /// Raw kernel image (Image or bzImage).
        kernel: PathBuf,
        /// Emit machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Patch a raw kernel image with one or more kernel modules.
    Patch {
        /// Input raw kernel image.
        #[arg(short = 'i', long)]
        input: PathBuf,
        /// Output path for the patched image.
        #[arg(short = 'o', long)]
        output: PathBuf,
        /// Kernel module(s) to inject, in load order.
        #[arg(short = 'm', long = "module", value_name = "KO", required = true)]
        module: Vec<PathBuf>,
        /// Per-module load arguments (<TARGET>=<ARGS>).
        #[arg(long = "module-args-for", value_name = "TARGET=ARGS")]
        module_args_for: Vec<String>,
        /// Mark a module as optional (<TARGET>).
        #[arg(long = "optional-module", value_name = "TARGET")]
        optional_module: Vec<String>,
        /// Refuse to re-patch an already patched image.
        #[arg(long = "no-repatch")]
        no_repatch: bool,
        /// Do not write the output; only verify the patched result.
        #[arg(long = "verify-only")]
        verify_only: bool,
        /// Rewrite the injected modules' vermagic to match this kernel.
        #[arg(long)]
        override_vermagic: bool,
    },
    /// Verify a patched raw kernel image.
    Verify {
        /// Patched raw kernel image.
        kernel: PathBuf,
    },
    /// Restore a patched raw kernel image to its original bytes.
    Restore {
        /// Input patched raw kernel image.
        #[arg(short = 'i', long)]
        input: PathBuf,
        /// Output path for the restored image.
        #[arg(short = 'o', long)]
        output: PathBuf,
    },
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Arches => {
            for arch in supported_arches() {
                println!("{arch}");
            }
        }
        Command::Inspect { kernel, json } => {
            let bytes = read_file(&kernel)?;
            let status = inspect(&bytes)?;
            if json {
                print_status_json(&status);
            } else {
                print_status(&status);
            }
        }
        Command::Patch {
            input,
            output,
            module,
            module_args_for,
            optional_module,
            no_repatch,
            verify_only,
            override_vermagic,
        } => {
            let kernel = read_file(&input)?;
            let modules = build_modules(&module, &module_args_for, &optional_module)?;
            let mut protected_inputs: Vec<&Path> = Vec::with_capacity(1 + module.len());
            protected_inputs.push(input.as_path());
            for path in &module {
                protected_inputs.push(path.as_path());
            }
            if !verify_only {
                ensure_distinct_output(&output, &protected_inputs)?;
            }
            let options = PatchOptions {
                allow_repatch: !no_repatch,
                verify_after_patch: true,
                override_vermagic,
            };
            let patched = patch(&kernel, &modules, &options)?;
            print_patch(&patched);
            if verify_only {
                let report = verify(&patched.patched_kernel)?;
                print_verify(&report);
                println!("- Nothing written (--verify-only)");
            } else {
                write_file(&output, &protected_inputs, &patched.patched_kernel)?;
                println!("- Output written to {}", output.display());
            }
        }
        Command::Verify { kernel } => {
            let bytes = read_file(&kernel)?;
            let report = verify(&bytes)?;
            print_verify(&report);
        }
        Command::Restore { input, output } => {
            let bytes = read_file(&input)?;
            ensure_distinct_output(&output, &[input.as_path()])?;
            let restored = restore(&bytes)?;
            print_restore(&restored);
            write_file(&output, &[input.as_path()], &restored.restored_kernel)?;
            println!("- Output written to {}", output.display());
        }
    }
    Ok(())
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

fn normalize_output_path(path: &Path) -> Result<Option<PathBuf>> {
    match fs::canonicalize(path) {
        Ok(canonical) => Ok(Some(canonical)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let Some(file_name) = path.file_name() else {
                return Ok(None);
            };
            let parent = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            match fs::canonicalize(parent) {
                Ok(canon_parent) => Ok(Some(canon_parent.join(file_name))),
                Err(parent_error) if parent_error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(parent_error) => Err(parent_error)
                    .with_context(|| format!("cannot resolve output parent {}", parent.display())),
            }
        }
        Err(error) => {
            Err(error).with_context(|| format!("cannot resolve output {}", path.display()))
        }
    }
}

fn ensure_distinct_output(output: &Path, protected_inputs: &[&Path]) -> Result<()> {
    if output.is_dir() {
        bail!("output path is a directory: {}", output.display());
    }
    let Some(normalized_output) = normalize_output_path(output)? else {
        return Ok(());
    };
    for input in protected_inputs {
        let normalized_input = fs::canonicalize(input)
            .with_context(|| format!("cannot resolve input {}", input.display()))?;
        ensure!(
            normalized_output != normalized_input,
            "refusing to overwrite input file {}",
            input.display()
        );
    }
    Ok(())
}

fn create_unique_temp_file(parent: &Path, target: &Path) -> Result<(PathBuf, fs::File)> {
    let file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("output");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());

    for attempt in 0..64_u32 {
        let tmp_path = parent.join(format!(".{file_name}.tmp.{pid}.{nanos}.{attempt}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(file) => return Ok((tmp_path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("cannot create temporary file {}", tmp_path.display())
                });
            }
        }
    }
    bail!(
        "cannot allocate unique temporary file in {}",
        parent.display()
    );
}

fn write_file(path: &Path, protected_inputs: &[&Path], data: &[u8]) -> Result<()> {
    ensure_distinct_output(path, protected_inputs)?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .with_context(|| format!("cannot create output directory {}", parent.display()))?;

    let (tmp_path, mut tmp_file) = create_unique_temp_file(parent, path)?;
    let write_result = (|| -> io::Result<()> {
        tmp_file.write_all(data)?;
        tmp_file.sync_all()?;
        Ok(())
    })();
    drop(tmp_file);
    if let Err(error) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(error).with_context(|| format!("cannot write {}", path.display()));
    }
    if let Err(error) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(error).with_context(|| format!("cannot replace {}", path.display()));
    }
    Ok(())
}

struct ModuleMeta {
    path: PathBuf,
    stem: Option<String>,
    name: Option<String>,
    bytes: Vec<u8>,
}

fn resolve_module_inputs(
    metas: &[ModuleMeta],
    module_args_for: &[String],
    optional_module: &[String],
) -> Result<Vec<(String, bool)>> {
    let candidates: Vec<ModuleSelectorCandidate<'_>> = metas
        .iter()
        .map(|meta| ModuleSelectorCandidate {
            name: meta.name.as_deref(),
            file_stem: meta.stem.as_deref(),
        })
        .collect();

    let mut args: Vec<Option<String>> = vec![None; metas.len()];
    for entry in module_args_for {
        let Some((target, raw)) = entry.split_once('=') else {
            bail!("invalid --module-args-for '{entry}': expected <TARGET>=<ARGS>");
        };
        let index = resolve_module_selector(&candidates, target)?;
        ensure!(
            args[index].is_none(),
            "duplicate --module-args-for assignment for module #{index} (target '{target}')"
        );
        args[index] = Some(raw.to_owned());
    }

    let mut optional = vec![false; metas.len()];
    for target in optional_module {
        let index = resolve_module_selector(&candidates, target)?;
        optional[index] = true;
    }

    Ok(args
        .into_iter()
        .zip(optional)
        .map(|(arg, is_optional)| (arg.unwrap_or_default(), is_optional))
        .collect())
}

fn build_modules(
    paths: &[PathBuf],
    module_args_for: &[String],
    optional_module: &[String],
) -> Result<Vec<ModuleInput>> {
    ensure!(!paths.is_empty(), "at least one --module is required");
    let mut metas = Vec::with_capacity(paths.len());
    for path in paths {
        let bytes = read_file(path)?;
        let info = inspect_module(&bytes).ok();
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_owned);
        metas.push(ModuleMeta {
            path: path.clone(),
            stem,
            name: info.map(|info| info.name),
            bytes,
        });
    }

    let policies = resolve_module_inputs(&metas, module_args_for, optional_module)?;

    Ok(metas
        .into_iter()
        .zip(policies)
        .map(|(meta, (args, optional))| {
            let label = meta.name.clone().or_else(|| meta.stem.clone()).or_else(|| {
                meta.path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned)
            });
            ModuleInput {
                bytes: meta.bytes,
                args,
                optional,
                label,
            }
        })
        .collect())
}

fn print_patch(output: &lkm_injector::PatchOutput) {
    println!("- Architecture: {}", output.arch);
    println!("- Kernel: {}", output.kernel_release);
    if output.repatched {
        println!("- Previous injection: undone (repatched)");
    }
    println!(
        "- Capsule: offset 0x{:x}, {} bytes",
        output.capsule_offset, output.capsule_size
    );
    println!(
        "- Bootstrap: offset 0x{:x}, {} bytes",
        output.bootstrap_offset, output.bootstrap_size
    );
    for module in &output.modules {
        println!(
            "- Module[{}] {}: {} bytes, optional={}, args={:?}, fixups={}, unresolved={}",
            module.index,
            module.name,
            module.size,
            module.optional,
            module.args,
            module.fixup_count,
            module.unresolved.len()
        );
        if let Some(vermagic) = &module.vermagic {
            println!(
                "  - Vermagic overridden: {} -> {}",
                vermagic.previous, vermagic.current
            );
        }
    }
    for (label, value) in &output.details {
        if label.is_empty() {
            println!("- {value}");
        } else {
            println!("- {label}: {value}");
        }
    }
}

fn print_verify(report: &lkm_injector::VerifyReport) {
    println!("- Architecture: {}", report.arch);
    println!("- Patched: {}", if report.patched { "yes" } else { "no" });
    println!(
        "- Capsule: offset 0x{:x}, {} bytes",
        report.capsule_offset, report.capsule_size
    );
    println!(
        "- Undone: {} patched instructions, {} bootstrap caves",
        report.patched_sites, report.patched_caves
    );
    println!(
        "- Original kernel image: 0x{:x} bytes",
        report.original_content_len
    );
    for (label, value) in &report.details {
        if label.is_empty() {
            println!("- {value}");
        } else {
            println!("- {label}: {value}");
        }
    }
}

fn print_restore(output: &lkm_injector::RestoreOutput) {
    println!("- Architecture: {}", output.arch);
    println!(
        "- Capsule: offset 0x{:x}, {} bytes removed",
        output.capsule_offset, output.capsule_size
    );
    println!(
        "- Undone: {} patched instructions, {} bootstrap caves",
        output.patched_sites, output.patched_caves
    );
    println!(
        "- Kernel image: 0x{:x} bytes, SHA-256 matches the original",
        output.original_content_len
    );
    for (label, value) in &output.details {
        if label.is_empty() {
            println!("- {value}");
        } else {
            println!("- {label}: {value}");
        }
    }
}

fn print_status(status: &lkm_injector::KernelStatus) {
    println!("- Architecture: {}", status.arch);
    println!("- Architecture supported: {}", status.arch_supported);
    println!("- Patched: {}", if status.patched { "yes" } else { "no" });
    if let Some(release) = &status.kernel_release {
        println!("- Kernel: {release}");
    }
    if let Some(version) = status.capsule_version {
        println!("- Capsule version: {version}");
    }
    if let Some(version) = status.restore_version {
        println!("- Restore record version: {version}");
    }
    if let (Some(offset), Some(size)) = (status.capsule_offset, status.capsule_size) {
        println!("- Capsule: offset 0x{offset:x}, {size} bytes");
    }
    println!("- Restorable: {}", status.restorable);
    for module in &status.modules {
        println!(
            "- Module: {} (vermagic={:?}, arch={:?})",
            module.name,
            module.vermagic,
            module.arch.map(Arch::name)
        );
    }
}

fn print_status_json(status: &lkm_injector::KernelStatus) {
    let modules = status
        .modules
        .iter()
        .map(|module| {
            format!(
                "{{\"name\": \"{}\", \"vermagic\": {}, \"arch\": {}}}",
                json_escape(&module.name),
                match &module.vermagic {
                    Some(value) => format!("\"{}\"", json_escape(value)),
                    None => "null".to_owned(),
                },
                match module.arch {
                    Some(arch) => format!("\"{}\"", arch.name()),
                    None => "null".to_owned(),
                }
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    println!(
        concat!(
            "{{",
            "\"arch\": \"{}\", ",
            "\"arch_supported\": {}, ",
            "\"patched\": {}, ",
            "\"capsule_version\": {}, ",
            "\"restore_version\": {}, ",
            "\"restorable\": {}, ",
            "\"kernel_release\": {}, ",
            "\"capsule_offset\": {}, ",
            "\"capsule_size\": {}, ",
            "\"modules\": [{}]",
            "}}"
        ),
        status.arch.name(),
        status.arch_supported,
        status.patched,
        json_option_u32(status.capsule_version),
        json_option_u16(status.restore_version),
        status.restorable,
        match &status.kernel_release {
            Some(value) => format!("\"{}\"", json_escape(value)),
            None => "null".to_owned(),
        },
        json_option_usize(status.capsule_offset),
        json_option_usize(status.capsule_size),
        modules,
    );
}

fn json_option_u32(value: Option<u32>) -> String {
    value.map_or_else(|| "null".to_owned(), |value| value.to_string())
}

fn json_option_u16(value: Option<u16>) -> String {
    value.map_or_else(|| "null".to_owned(), |value| value.to_string())
}

fn json_option_usize(value: Option<usize>) -> String {
    value.map_or_else(|| "null".to_owned(), |value| value.to_string())
}

fn json_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            control if control.is_control() => {
                escaped.push_str(&format!("\\u{:04x}", u32::from(control)));
            }
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "lkm-injector-cli-{name}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn patch_requires_at_least_one_module() {
        assert!(
            Cli::try_parse_from(["lkm-injector", "patch", "-i", "in.img", "-o", "out.img"])
                .is_err()
        );
        assert!(
            Cli::try_parse_from([
                "lkm-injector",
                "patch",
                "-i",
                "in.img",
                "-o",
                "out.img",
                "-m",
                "a.ko",
            ])
            .is_ok()
        );
    }

    #[test]
    fn resolve_module_inputs_rejects_duplicate_module_args_for() {
        let metas = vec![
            ModuleMeta {
                path: PathBuf::from("a.ko"),
                stem: Some("a".to_owned()),
                name: Some("mod_a".to_owned()),
                bytes: Vec::new(),
            },
            ModuleMeta {
                path: PathBuf::from("b.ko"),
                stem: Some("b".to_owned()),
                name: Some("mod_b".to_owned()),
                bytes: Vec::new(),
            },
        ];

        let ok = resolve_module_inputs(
            &metas,
            &["mod_a=foo=1".to_owned(), "#1=bar=2".to_owned()],
            &["b".to_owned()],
        )
        .unwrap();
        assert_eq!(
            ok,
            vec![("foo=1".to_owned(), false), ("bar=2".to_owned(), true)]
        );

        let err = resolve_module_inputs(
            &metas,
            &["0=foo=1".to_owned(), "mod_a=bar=2".to_owned()],
            &[],
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("duplicate --module-args-for"),
            "{err}"
        );
    }

    #[test]
    fn write_file_rejects_input_overwrite_and_writes_atomically() {
        let dir = test_temp_dir("write");
        let input = dir.join("kernel.img");
        let output = dir.join("patched.img");
        fs::write(&input, b"original").unwrap();

        let same_err = write_file(&input, &[input.as_path()], b"new").unwrap_err();
        assert!(
            same_err.to_string().contains("refusing to overwrite"),
            "{same_err}"
        );

        let dotted = dir.join(".").join("kernel.img");
        let dotted_err = write_file(&dotted, &[input.as_path()], b"new").unwrap_err();
        assert!(
            dotted_err.to_string().contains("refusing to overwrite"),
            "{dotted_err}"
        );
        assert_eq!(fs::read(&input).unwrap(), b"original");

        write_file(&output, &[input.as_path()], b"patched").unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"patched");

        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");

        let _ = fs::remove_dir_all(&dir);
    }
}
