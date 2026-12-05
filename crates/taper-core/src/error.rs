//! Errors returned by the TaperTools library.
//!
//! Every fallible function returns [`Result<T>`], an alias for
//! `std::result::Result<T, Error>`. Most errors name the file they concern,
//! because a batch job over a hundred files is useless if it only says
//! "unexpected end of file" without saying which one.

use std::path::PathBuf;

/// Everything that can go wrong. The `Display` text is written for people:
/// the GUI and the command line print it as it is.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Reading or writing `path` failed (missing file, permission denied, disk full, ...).
    #[error("{path}: {source}")]
    Io {
        /// The file being read or written.
        path: PathBuf,
        /// What the operating system reported.
        #[source]
        source: std::io::Error,
    },
    /// An I/O error with no file attached (rare: prefer [`IoContext::at`]).
    #[error(transparent)]
    RawIo(#[from] std::io::Error),
    /// The file isn't an audio format TaperTools reads (checked from its
    /// contents, not its extension).
    #[error("{0}: not a supported audio file")]
    Unsupported(PathBuf),
    /// The file is in a known format but is damaged or uses a variant TaperTools
    /// can't handle; `msg` says what is wrong.
    #[error("{path}: {msg}")]
    Format {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        msg: String,
    },
    /// Anything else (bad options, a plugin refusing to load, a network error).
    #[error("{0}")]
    Msg(String),
}

/// Shorthand for results carrying an [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// A free-form error message.
    pub fn msg(s: impl Into<String>) -> Self {
        Error::Msg(s.into())
    }
    /// A problem with the contents of the file at `path`.
    pub fn format(path: impl Into<PathBuf>, msg: impl Into<String>) -> Self {
        Error::Format { path: path.into(), msg: msg.into() }
    }
}

/// Attach a path to an io::Error.
pub trait IoContext<T> {
    /// Turn an `io::Error` into [`Error::Io`] naming `path`:
    /// `File::open(p).at(p)?`.
    fn at(self, path: &std::path::Path) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn at(self, path: &std::path::Path) -> Result<T> {
        self.map_err(|source| Error::Io { path: path.to_path_buf(), source })
    }
}
