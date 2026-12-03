//!
//! Standalone command-line front end for the LKM injector.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use lkm_injector::{
    Arch, ModuleInput, PatchOptions, inspect, inspect_module, patch, restore, supported_arches,
    verify,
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
        #[arg(short = 'm', long = "module", value_name = "KO")]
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

fn run() -> lkm_injector::Result<()> {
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
                write_file(&output, &patched.patched_kernel)?;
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
            let restored = restore(&bytes)?;
            print_restore(&restored);
            write_file(&output, &restored.restored_kernel)?;
            println!("- Output written to {}", output.display());
        }
    }
    Ok(())
}

fn read_file(path: &Path) -> lkm_injector::Result<Vec<u8>> {
    fs::read(path).map_err(|error| {
        lkm_injector::Error::Other(anyhow::anyhow!("cannot read {}: {error}", path.display()))
    })
}

fn write_file(path: &Path, data: &[u8]) -> lkm_injector::Result<()> {
    fs::write(path, data).map_err(|error| {
        lkm_injector::Error::Other(anyhow::anyhow!("cannot write {}: {error}", path.display()))
    })
}

struct ModuleMeta {
    path: PathBuf,
    stem: Option<String>,
    name: Option<String>,
    bytes: Vec<u8>,
}

fn build_modules(
    paths: &[PathBuf],
    module_args_for: &[String],
    optional_module: &[String],
) -> lkm_injector::Result<Vec<ModuleInput>> {
    if paths.is_empty() {
        return Err(lkm_injector::Error::Other(anyhow::anyhow!(
            "at least one --module is required"
        )));
    }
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

    let mut args = vec![String::new(); metas.len()];
    let mut optional = vec![false; metas.len()];
    for entry in module_args_for {
        let Some((target, raw)) = entry.split_once('=') else {
            return Err(lkm_injector::Error::Other(anyhow::anyhow!(
                "invalid --module-args-for '{entry}': expected <TARGET>=<ARGS>"
            )));
        };
        let index = resolve_target(&metas, target)?;
        args[index] = raw.to_owned();
    }
    for target in optional_module {
        let index = resolve_target(&metas, target)?;
        optional[index] = true;
    }

    Ok(metas
        .into_iter()
        .zip(args)
        .zip(optional)
        .map(|((meta, args), optional)| {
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

fn resolve_target(metas: &[ModuleMeta], target: &str) -> lkm_injector::Result<usize> {
    let stripped = target.strip_prefix('#').unwrap_or(target);
    if !stripped.is_empty() && stripped.bytes().all(|byte| byte.is_ascii_digit()) {
        let index: usize = stripped.parse().map_err(|_| {
            lkm_injector::Error::Other(anyhow::anyhow!("invalid module index target '{target}'"))
        })?;
        if index >= metas.len() {
            return Err(lkm_injector::Error::Other(anyhow::anyhow!(
                "module target '{target}' is out of range ({} modules)",
                metas.len()
            )));
        }
        return Ok(index);
    }
    let mut matches = Vec::new();
    for (index, meta) in metas.iter().enumerate() {
        if meta.name.as_deref() == Some(target) || meta.stem.as_deref() == Some(target) {
            matches.push(index);
        }
    }
    match matches.as_slice() {
        [] => Err(lkm_injector::Error::Other(anyhow::anyhow!(
            "module target '{target}' did not match any module"
        ))),
        [index] => Ok(*index),
        _ => Err(lkm_injector::Error::Other(anyhow::anyhow!(
            "module target '{target}' is ambiguous; use a 0-based index or #index"
        ))),
    }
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
