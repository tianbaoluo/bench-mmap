use std::io;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum JournalError {
  #[error("IO Error: {0}")]
  IO(#[from] io::Error),
  #[error("File does not exists {0} : {1}")]
  FileNotFound(PathBuf, io::Error),
  #[error("Writer is initializing: {0}")]
  Initializing(PathBuf),
  #[error("open {0} error: {1} io: {2}")]
  OpenIOError(PathBuf, String, io::Error),
  #[error("open {0} error: {1}")]
  OpenError(PathBuf, String),
  #[error("Macos Link Error: {0}")]
  LinkOpenFailed(io::Error),
  #[error("{0} version mismatch, required {1}, found {2}")]
  VersionMismatch(PathBuf, u32, u32),
  #[error("{0} header-length mismatch, required {1}, found {2}")]
  HeaderLengthMismatch(PathBuf, u32, u32),
  #[error("{0} page-size mismatch, required {1}, found {2}")]
  PageSizeMismatch(PathBuf, usize, usize),
}

pub type Result<T> = std::result::Result<T, JournalError>;
