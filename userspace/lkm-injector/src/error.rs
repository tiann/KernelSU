//!
//! The public error type of the LKM injector.

use std::fmt;

use crate::types::Arch;

/// Errors returned by the public injector API.
#[derive(Debug)]
pub enum Error {
    /// The kernel image belongs to an architecture this build cannot handle.
    UnsupportedArchitecture(Arch),
    /// The input is not a recognized raw kernel image.
    UnrecognizedKernel,
    /// The image already carries an injection and repatching was not allowed.
    AlreadyPatched,
    /// The image carries no injection to restore or verify.
    NotPatched,
    /// A kernel module (.ko) is malformed.
    InvalidModule(String),
    /// A restore record inside the image is malformed.
    InvalidRestoreRecord(String),
    /// The image carries an older capsule that cannot be restored or updated.
    LegacyCapsule(String),
    /// Any other failure.
    Other(anyhow::Error),
}

/// Convenience alias for results produced by this crate.
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnsupportedArchitecture(arch) => {
                write!(f, "architecture {arch} is not supported by this build")
            }
            Error::UnrecognizedKernel => write!(f, "unrecognized raw kernel image format"),
            Error::AlreadyPatched => write!(f, "the kernel image is already patched"),
            Error::NotPatched => write!(f, "the kernel image is not patched"),
            Error::InvalidModule(message) => write!(f, "invalid kernel module: {message}"),
            Error::InvalidRestoreRecord(message) => {
                write!(f, "invalid restore record: {message}")
            }
            Error::LegacyCapsule(message) => write!(f, "legacy capsule: {message}"),
            Error::Other(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Other(error) => error.source(),
            _ => None,
        }
    }
}

impl From<anyhow::Error> for Error {
    fn from(error: anyhow::Error) -> Self {
        // Preserve an explicitly raised `Error` variant across `anyhow::Result`
        // instead of guessing from the message text.
        error.downcast::<Error>().unwrap_or_else(Error::Other)
    }
}
