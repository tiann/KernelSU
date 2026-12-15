//!
//! Assembles the per-architecture LKM bootstrap stubs (.S) into ET_REL objects
//! that are embedded into the library with include_bytes!.
//!
//! Assembly is driven purely by Cargo features: when neither arch-arm64 nor
//! arch-x86_64 is enabled nothing is produced and the build script exits.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const EM_AARCH64: u16 = 183;
const EM_X86_64: u16 = 62;

const ARM64_SOURCE: &str = "asm/bootstrap_arm64.S";
const ARM64_PREPARED: &str = ".bootstrap_arm64.o";
const ARM64_OUTPUT: &str = "bootstrap_arm64.o";
const ARM64_OBJECT_ENVS: &[&str] = &[
    "LKM_INJECTOR_BOOTSTRAP_OBJECT_ARM64",
    "KSU_LKM_BOOTSTRAP_OBJECT",
];
const ARM64_CC_ENVS: &[&str] = &[
    "LKM_INJECTOR_BOOTSTRAP_CC_ARM64",
    "KSU_LKM_BOOTSTRAP_CC_AARCH64",
    "LKM_INJECTOR_BOOTSTRAP_CC",
    "KSU_LKM_BOOTSTRAP_CC",
];

const X86_64_SOURCE: &str = "asm/bootstrap_x86_64.S";
const X86_64_PREPARED: &str = ".bootstrap_x86_64.o";
const X86_64_OUTPUT: &str = "bootstrap_x86_64.o";
const X86_64_OBJECT_ENVS: &[&str] = &[
    "LKM_INJECTOR_BOOTSTRAP_OBJECT_X86_64",
    "KSU_LKM_BOOTSTRAP_X86_OBJECT",
];
const X86_64_CC_ENVS: &[&str] = &[
    "LKM_INJECTOR_BOOTSTRAP_CC_X86_64",
    "KSU_LKM_BOOTSTRAP_CC_X86_64",
    "LKM_INJECTOR_BOOTSTRAP_CC",
    "KSU_LKM_BOOTSTRAP_CC",
];

struct BootstrapSpec {
    source: &'static str,
    prepared: &'static str,
    output: &'static str,
    object_envs: &'static [&'static str],
    cc_envs: &'static [&'static str],
    machine: u16,
    /// Target triple passed to clang/llvm-mc, plus the GNU cross driver.
    triple: &'static str,
    gnu_driver: &'static str,
    label: &'static str,
}

const ARM64_SPEC: BootstrapSpec = BootstrapSpec {
    source: ARM64_SOURCE,
    prepared: ARM64_PREPARED,
    output: ARM64_OUTPUT,
    object_envs: ARM64_OBJECT_ENVS,
    cc_envs: ARM64_CC_ENVS,
    machine: EM_AARCH64,
    triple: "aarch64-linux-gnu",
    gnu_driver: "aarch64-linux-gnu-gcc",
    label: "AArch64",
};

const X86_64_SPEC: BootstrapSpec = BootstrapSpec {
    source: X86_64_SOURCE,
    prepared: X86_64_PREPARED,
    output: X86_64_OUTPUT,
    object_envs: X86_64_OBJECT_ENVS,
    cc_envs: X86_64_CC_ENVS,
    machine: EM_X86_64,
    triple: "x86_64-linux-gnu",
    gnu_driver: "x86_64-linux-gnu-gcc",
    label: "x86-64",
};

fn validate_bootstrap_object(path: &Path, machine: u16) -> io::Result<()> {
    let object = fs::read(path)?;
    let valid = object.len() >= 64
        && object.starts_with(b"\x7fELF")
        && object[4] == 2
        && object[5] == 1
        && u16::from_le_bytes([object[16], object[17]]) == 1
        && u16::from_le_bytes([object[18], object[19]]) == machine;
    if valid {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "bootstrap object must be a little-endian {} ELF64 ET_REL",
            if machine == EM_X86_64 {
                "x86-64"
            } else {
                "AArch64"
            }
        )))
    }
}

fn copy_bootstrap_object(source: &Path, output: &Path, machine: u16) -> io::Result<()> {
    validate_bootstrap_object(source, machine)?;
    fs::copy(source, output)?;
    Ok(())
}

fn ndk_clang() -> Option<PathBuf> {
    let ndk = env::var_os("ANDROID_NDK_HOME")
        .or_else(|| env::var_os("ANDROID_NDK_ROOT"))
        .map(PathBuf::from)?;
    let prebuilt = ndk.join("toolchains/llvm/prebuilt");
    let mut hosts = fs::read_dir(prebuilt)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    hosts.sort();
    hosts.into_iter().find_map(|host| {
        ["clang", "clang.exe"]
            .into_iter()
            .map(|name| host.join("bin").join(name))
            .find(|path| path.is_file())
    })
}

fn run_assembler(program: &Path, arguments: &[OsString]) -> Result<(), String> {
    let output = Command::new(program)
        .args(arguments)
        .output()
        .map_err(|error| format!("{}: {error}", program.display()))?;
    if output.status.success() {
        return Ok(());
    }
    let details = if output.stderr.is_empty() {
        &output.stdout
    } else {
        &output.stderr
    };
    Err(format!(
        "{}: {}",
        program.display(),
        String::from_utf8_lossy(details).trim()
    ))
}

fn is_prepared_up_to_date(prepared: &Path, source: &Path) -> bool {
    let Ok(prepared_meta) = fs::metadata(prepared) else {
        return false;
    };
    let Ok(source_meta) = fs::metadata(source) else {
        return false;
    };
    let (Ok(prepared_mtime), Ok(source_mtime)) = (prepared_meta.modified(), source_meta.modified())
    else {
        return false;
    };
    prepared_mtime >= source_mtime
}

fn env_value<'a>(names: &[&'a str]) -> Option<(&'a str, OsString)> {
    names.iter().copied().find_map(|name| {
        let value = env::var_os(name)?;
        if value.is_empty() {
            None
        } else {
            Some((name, value))
        }
    })
}

fn host_matches_spec(machine: u16) -> bool {
    cfg!(target_os = "linux")
        && ((machine == EM_AARCH64 && cfg!(target_arch = "aarch64"))
            || (machine == EM_X86_64 && cfg!(target_arch = "x86_64")))
}

fn assemble_bootstrap(spec: &BootstrapSpec) {
    println!("cargo:rerun-if-changed={}", spec.source);
    for name in spec.object_envs.iter().chain(spec.cc_envs.iter()) {
        println!("cargo:rerun-if-env-changed={name}");
    }
    println!("cargo:rerun-if-env-changed=ANDROID_NDK_HOME");
    println!("cargo:rerun-if-env-changed=ANDROID_NDK_ROOT");
    println!("cargo:rerun-if-env-changed=PATH");

    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let source = manifest.join(spec.source);
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(spec.output);

    if let Some((env_name, prebuilt)) = env_value(spec.object_envs) {
        let prebuilt = PathBuf::from(prebuilt);
        println!("cargo:rerun-if-changed={}", prebuilt.display());
        copy_bootstrap_object(&prebuilt, &output, spec.machine).unwrap_or_else(|error| {
            panic!("cannot use {env_name} {}: {error}", prebuilt.display())
        });
        return;
    }

    let explicit_cc = env_value(spec.cc_envs);

    // A cross build may prepare this file on the host before entering the
    // container. Explicit compiler overrides take precedence, and a missing
    // prepared object must not emit rerun-if-changed or Cargo will rebuild on
    // every invocation.
    let prepared = manifest.join(spec.prepared);
    if explicit_cc.is_none() && prepared.exists() {
        println!("cargo:rerun-if-changed={}", prepared.display());
        if prepared.is_file() && is_prepared_up_to_date(&prepared, &source) {
            copy_bootstrap_object(&prepared, &output, spec.machine).unwrap_or_else(|error| {
                panic!(
                    "cannot use prepared bootstrap object {}: {error}",
                    prepared.display()
                )
            });
            return;
        }
    }

    let mut errors = Vec::new();
    let mut drivers = Vec::<(Option<&'static str>, PathBuf)>::new();
    if let Some((env_name, compiler)) = explicit_cc {
        drivers.push((Some(env_name), PathBuf::from(compiler)));
    }
    drivers.push((None, PathBuf::from(spec.gnu_driver)));
    if host_matches_spec(spec.machine) {
        drivers.push((None, PathBuf::from("gcc")));
        drivers.push((None, PathBuf::from("cc")));
    }
    if let Some(clang) = ndk_clang() {
        drivers.push((None, clang));
    }
    drivers.push((None, PathBuf::from("clang")));

    for (cc_env, driver) in drivers {
        let mut arguments = Vec::<OsString>::new();
        if driver
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains("clang"))
        {
            arguments.push(format!("--target={}", spec.triple).into());
        }
        arguments.extend([
            "-c".into(),
            "-o".into(),
            output.as_os_str().to_owned(),
            source.as_os_str().to_owned(),
        ]);
        match run_assembler(&driver, &arguments) {
            Ok(()) => match validate_bootstrap_object(&output, spec.machine) {
                Ok(()) => return,
                Err(error) => {
                    let _ = fs::remove_file(&output);
                    let detail = format!("{}: {error}", driver.display());
                    errors.push(match cc_env {
                        Some(env_name) => format!("{env_name} ({detail})"),
                        None => detail,
                    });
                }
            },
            Err(error) => errors.push(match cc_env {
                Some(env_name) => format!("{env_name} ({error})"),
                None => error,
            }),
        }
    }

    let llvm_mc = PathBuf::from("llvm-mc");
    let llvm_arguments = [
        format!("-triple={}", spec.triple).into(),
        "-filetype=obj".into(),
        "-o".into(),
        output.as_os_str().to_owned(),
        source.as_os_str().to_owned(),
    ];
    match run_assembler(&llvm_mc, &llvm_arguments) {
        Ok(()) => {
            validate_bootstrap_object(&output, spec.machine)
                .expect("llvm-mc produced an invalid bootstrap object");
        }
        Err(error) => {
            errors.push(error);
            panic!(
                "cannot assemble the {} LKM bootstrap; install a {} GNU compiler, clang, or llvm-mc, or set {}:\n{}",
                spec.label,
                spec.label,
                spec.object_envs[0],
                errors.join("\n")
            );
        }
    }
}

fn main() {
    let arm64 = env::var_os("CARGO_FEATURE_ARCH_ARM64").is_some();
    let x86_64 = env::var_os("CARGO_FEATURE_ARCH_X86_64").is_some();
    if !arm64 && !x86_64 {
        return;
    }
    if arm64 {
        assemble_bootstrap(&ARM64_SPEC);
    }
    if x86_64 {
        assemble_bootstrap(&X86_64_SPEC);
    }
}
