//! Resolve a single worker module without giving it filesystem or network access.

use core::time::Duration;
use std::{
	fs,
	io::{self, Read},
	path::{Component, Path},
};
use url::Url;

const MODULE_LIMIT: usize = 16 * 1024 * 1024;

/// Location of a product's JavaScript entry module.
#[derive(uniffi::Enum)]
pub enum WorkerSource {
	/// A published product or a locally bundled archive.
	Archive {
		/// Absolute path of the archive directory.
		root: String,
		/// Decoded file path relative to the root.
		entrypoint: String,
	},
	/// An explicitly configured development server.
	Development {
		/// Complete HTTP or HTTPS module URL.
		url: String,
	},
	/// An entry installed directly in the host's script store.
	Installed {
		/// UTF-8 module bytes.
		source: Vec<u8>,
	},
}

/// Why the core could not load an entry module.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum Error {
	/// The requested file is outside the product's directory.
	#[error("worker entrypoint must be a file inside the archive")]
	Path,
	/// The development server URL cannot identify a worker.
	#[error("expected an HTTP(S) development worker URL")]
	Url,
	/// The fetched module exceeded the interpreter's input limit.
	#[error("worker module exceeds 16 MiB")]
	TooLarge,
	/// The module was not UTF-8.
	#[error("invalid worker module encoding: {0}")]
	Encoding(#[from] std::string::FromUtf8Error),
	/// The archive file could not be read.
	#[error(transparent)]
	File(#[from] io::Error),
	/// The filesystem task was interrupted.
	#[error(transparent)]
	Task(#[from] tokio::task::JoinError),
	/// The development server did not serve a successful response.
	#[error("worker request failed with HTTP {0}")]
	Status(reqwest::StatusCode),
	/// The development server did not return a module.
	#[error(transparent)]
	Fetch(#[from] reqwest::Error),
}

/// A validated worker entry, ready for the interpreter.
#[derive(Debug)]
pub struct Module {
	/// The name shown in module errors.
	pub entry: String,
	/// UTF-8 module text.
	pub source: String,
}

/// Read the entry name and at most 16 MiB of UTF-8 JavaScript.
///
/// Fails on an invalid location, failed read or invalid module encoding.
pub async fn load(source: WorkerSource) -> Result<Module, Error> {
	let (entry, bytes) = match source {
		WorkerSource::Archive { root, entrypoint } => {
			tokio::task::spawn_blocking(move || archive(&root, entrypoint)).await??
		},
		WorkerSource::Development { url } => {
			let bytes = download(&url).await?;
			(url, bytes)
		},
		WorkerSource::Installed { source } => ("worker.js".into(), source),
	};
	if bytes.len() > MODULE_LIMIT {
		return Err(Error::TooLarge);
	}
	Ok(Module { entry, source: String::from_utf8(bytes)? })
}

fn archive(root: &str, entry: String) -> Result<(String, Vec<u8>), Error> {
	let root = Path::new(root);
	if !root.is_absolute() ||
		entry.contains('\\') ||
		Path::new(&entry)
			.components()
			.any(|segment| !matches!(segment, Component::Normal(_) | Component::CurDir))
	{
		return Err(Error::Path);
	}
	let root = root.canonicalize()?;
	let path = root.join(&entry).canonicalize()?;
	if !path.starts_with(&root) || !path.is_file() {
		return Err(Error::Path);
	}
	let mut bytes = Vec::new();
	fs::File::open(path)?.take(MODULE_LIMIT as u64 + 1).read_to_end(&mut bytes)?;
	Ok((entry, bytes))
}

async fn download(url: &str) -> Result<Vec<u8>, Error> {
	let url = Url::parse(url).map_err(|_| Error::Url)?;
	if !matches!(url.scheme(), "http" | "https") ||
		!url.username().is_empty() ||
		url.password().is_some()
	{
		return Err(Error::Url);
	}
	let mut response = reqwest::Client::builder()
		.timeout(Duration::from_secs(30))
		.redirect(reqwest::redirect::Policy::none())
		.build()?
		.get(url)
		.send()
		.await?;
	if !response.status().is_success() {
		return Err(Error::Status(response.status()));
	}
	let mut bytes = Vec::new();
	while let Some(chunk) = response.chunk().await? {
		if chunk.len() > MODULE_LIMIT - bytes.len() {
			return Err(Error::TooLarge);
		}
		bytes.extend_from_slice(&chunk);
	}
	Ok(bytes)
}

#[cfg(test)]
mod tests;
