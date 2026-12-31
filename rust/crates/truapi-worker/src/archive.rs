//! Reads module sources from the worker's folder and nowhere else.

use std::{
	fs, io,
	path::{Path, PathBuf},
};

/// Why a module could not be read.
#[derive(derive_more::Display)]
#[must_use]
pub enum ReadError {
	/// The file is missing or unreadable.
	#[display("{_0}")]
	Io(io::Error),
	/// The name resolves to a path outside the folder, for example through a symlink.
	#[display("it resolves outside the worker's folder")]
	OutsideArchive,
}

/// A worker's folder.
pub struct Archive {
	root: PathBuf,
}

impl Archive {
	/// The folder at `root`, which must exist.
	pub fn open(root: &Path) -> io::Result<Self> {
		Ok(Self { root: root.canonicalize()? })
	}

	/// The bytes of the module `name`, a path relative to the folder.
	pub fn read(&self, name: &str) -> Result<Vec<u8>, ReadError> {
		let path = self.root.join(name).canonicalize().map_err(ReadError::Io)?;
		if !path.starts_with(&self.root) {
			return Err(ReadError::OutsideArchive);
		}
		fs::read(&path).map_err(ReadError::Io)
	}
}
