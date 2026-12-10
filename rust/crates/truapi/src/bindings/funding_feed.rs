//! What the native funding feed tells the host, and the marker it leaves so
//! the host resumes funding at its next launch.

#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

/// The file under the core database directory whose presence says a
/// provider still works on a funding session.
#[cfg(not(target_arch = "wasm32"))]
const RESUME_MARKER: &str = "funding-resume";

/// What changed in the funding state a host reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FundingChangeKind {
	/// A session's record, progress, or whether it is acknowledged; the
	/// activity with it.
	Session,
	/// What a session's overlay offers.
	Options,
	/// A session's quote list.
	Quotes,
	/// The funding providers the host offers, and so whether funding is
	/// available.
	Providers,
}

/// The resume marker's path under `database_directory`.
#[cfg(not(target_arch = "wasm32"))]
fn resume_marker(database_directory: &Path) -> PathBuf {
	database_directory.join(RESUME_MARKER)
}

/// Leave or clear the resume marker under `database_directory`, so the host
/// starts funding at its next launch only while a provider still works on a
/// session.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_resume_marker(database_directory: &Path, in_progress: bool) {
	let marker = resume_marker(database_directory);
	let written = if in_progress {
		std::fs::write(&marker, b"")
	} else {
		match std::fs::remove_file(&marker) {
			Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
			other => other,
		}
	};
	if let Err(error) = written {
		let op = if in_progress { "write" } else { "remove" };
		tracing::error!(%error, op, "funding resume marker not written");
		crate::logging::CoreEvent::new(crate::markers::FUNDING_STORE_RESUME_MARKER_UNWRITTEN)
			.label("op", op)
			.label("cause", crate::bindings::io_kind_tag(error.kind()))
			.emit();
	}
}

/// Whether a provider still worked on a funding session when the runtime
/// over `database_directory` last ran, so the host starts it at launch to
/// let funding carry on. Read before any runtime is built.
#[uniffi::export]
#[cfg(not(target_arch = "wasm32"))]
pub fn funding_resume_pending(database_directory: String) -> bool {
	resume_marker(Path::new(&database_directory)).exists()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
