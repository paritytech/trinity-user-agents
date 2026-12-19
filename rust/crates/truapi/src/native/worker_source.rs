//! Resolve a native product worker from the applied release and local settings.

use crate::platform::{self, ExecutableKind, ProductId};
use url::{Position, Url};

/// A local script configured for a product.
///
/// The resolver ignores this setting whenever the applied release declares a worker.
#[derive(uniffi::Enum)]
pub enum WorkerFallback {
	/// An explicitly configured development server.
	Development {
		/// The complete HTTP or HTTPS module URL.
		url: String,
	},
	/// A script installed in the host's product file store.
	Installed {
		/// The entry file relative to the product directory.
		entrypoint: String,
	},
}

/// The location of a product's worker module for one launch.
///
/// Serve the entry and its relative imports from this location until the worker
/// stops. Resolve again after applying a product update.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum WorkerSource {
	/// The published worker archive in the host's applied content cache.
	Archive {
		/// The worker subname under the product's own network.
		content_id: ProductId,
		/// The entry file relative to the archive root.
		entrypoint: String,
	},
	/// A development server serving the module and its imports.
	Development {
		/// The module's HTTP or HTTPS origin, without a trailing slash.
		origin: String,
		/// The portion after the origin, including the leading slash, query and fragment.
		entrypoint: String,
	},
	/// A script installed directly under the product's name.
	Installed {
		/// The product that owns the installed files.
		content_id: ProductId,
		/// The entry file relative to the product directory.
		entrypoint: String,
	},
}

/// Choose the worker for the applied product release.
///
/// Pass the entrypoint from the same release as the cached archive. Only an
/// absent worker permits a local script. A failed manifest or archive lookup
/// must fail the launch. Returns `None` for a missing or invalid location.
#[uniffi::export]
pub fn resolve_worker_source(
	product_id: ProductId,
	published_entrypoint: Option<String>,
	fallback: Option<WorkerFallback>,
) -> Option<WorkerSource> {
	if let Some(entrypoint) = published_entrypoint {
		return Some(WorkerSource::Archive {
			content_id: product_id.executable(ExecutableKind::Worker).ok()?,
			entrypoint: file_entry(&entrypoint)?,
		});
	}
	match fallback? {
		WorkerFallback::Installed { entrypoint } => Some(WorkerSource::Installed {
			content_id: product_id,
			entrypoint: file_entry(&entrypoint)?,
		}),
		WorkerFallback::Development { url } => {
			let url = Url::parse(&url).ok()?;
			if !matches!(url.scheme(), "http" | "https") ||
				!url.username().is_empty() ||
				url.password().is_some()
			{
				return None;
			}
			Some(WorkerSource::Development {
				origin: url.origin().ascii_serialization(),
				entrypoint: url[Position::BeforePath..].to_owned(),
			})
		},
	}
}

fn file_entry(entrypoint: &str) -> Option<String> {
	let entry = entrypoint.trim_start_matches("./");
	if entry.trim() != entry ||
		entry.contains([':', '?', '#', '%']) ||
		!platform::is_archive_path(entry)
	{
		return None;
	}
	Some(entry.to_owned())
}

#[cfg(test)]
mod tests;
