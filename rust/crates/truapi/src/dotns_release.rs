use alloy_primitives::{B256, Bytes};
use alloy_sol_types::SolCall;
use thiserror::Error;

use crate::{
	dotns_name::{is_dns_label, normalize_host},
	dotns_views::{decode_view, tld_node},
	host_internal::product_manifest::RootManifest,
	host_logic::{
		dotns_gateway::{ContentResolver, DotnsCallError, DotnsRegistry, namehash_under},
		worker_manifest::app_release_version,
	},
};

/// The immutable content selected by one DotNS lookup.
#[derive(Debug, PartialEq, Eq)]
pub enum DotnsAppRelease {
	/// An unversioned base-name content record.
	Legacy {
		/// Canonical CID string.
		cid: String,
		/// The base-name owner when the deployment has a registry.
		owner: Option<[u8; 20]>,
	},
	/// The executable record and content of `app.<product>.<tld>`.
	Versioned {
		/// Canonical CID string.
		cid: String,
		/// The owner of the base name.
		owner: [u8; 20],
		/// The application version label, not the content identity.
		app_version: String,
		/// Executable JSON checked for schema version, App kind, and version label only.
		executable_manifest: String,
	},
}

/// Deployment information sourced by the trusted host.
#[derive(Debug, Clone, Copy)]
pub enum DotnsReleaseDeployment {
	/// A registry, optionally with a fixed content resolver for legacy publishers.
	Registry {
		/// Address of the registry contract, not the protocol registry.
		registry: [u8; 20],
		/// Used only when no root manifest and no base-name CID are published.
		fixed_legacy_resolver: Option<[u8; 20]>,
	},
	/// A deployment that serves only unversioned content.
	FixedLegacy {
		/// The trusted fixed content resolver.
		resolver: [u8; 20],
	},
}

/// DNS suffix and contracts for the same verified chain and block as the view provider.
pub struct DotnsReleaseContext<'a> {
	/// Deployment TLD, without the leading dot.
	pub tld: &'a str,
	/// Registry and resolver configuration verified by the host.
	pub deployment: DotnsReleaseDeployment,
}

/// Lookup failure, distinct from an absent release.
#[derive(Debug, Error)]
pub enum DotnsReleaseError {
	/// The name is not a base name on the selected deployment.
	#[error("name is not a DotNS base name on the selected deployment")]
	Name,
	/// The contract or transport did not complete the requested view.
	#[error("{operation}: {reason}")]
	View {
		/// The typed Solidity signature.
		operation: &'static str,
		/// The provider's failure reason.
		reason: String,
	},
	/// The response did not conform to the view return type.
	#[error("{operation}: {source}")]
	Decode {
		/// The typed Solidity signature.
		operation: &'static str,
		/// What failed ABI validation.
		source: DotnsCallError,
	},
	/// A manifest was published but cannot describe an App release.
	#[error("invalid {record} manifest: {reason}")]
	Manifest {
		/// Which manifest is malformed.
		record: &'static str,
		/// Parse or schema error.
		reason: String,
	},
	/// `contenthash` holds a value other than a canonical EIP-1577 IPFS CID.
	#[error("invalid IPFS contenthash")]
	Contenthash,
	/// A versioned release has no base owner.
	#[error("the versioned release has no base-name owner")]
	Owner,
}

impl DotnsReleaseContext<'_> {
	/// Read a release at one verified block supplied by the host. The callback
	/// returns raw ABI output, `None` for a confirmed unsupported view, or an
	/// error for a failed view. Only unsupported base `text` permits legacy lookup.
	pub async fn resolve(
		&self,
		name: &str,
		mut view: impl AsyncFnMut([u8; 20], Vec<u8>) -> Result<Option<Vec<u8>>, String>,
	) -> Result<Option<DotnsAppRelease>, DotnsReleaseError> {
		let name = normalize_host(name);
		let (label, tld) = name.split_once('.').ok_or(DotnsReleaseError::Name)?;
		if !is_dns_label(label) || !is_dns_label(self.tld) || tld != self.tld {
			return Err(DotnsReleaseError::Name);
		}
		let node: B256 = namehash_under(&tld_node(self.tld), label).into();
		let (registry, fixed_legacy) = match self.deployment {
			DotnsReleaseDeployment::FixedLegacy { resolver } => {
				return Ok(read_cid(&mut view, resolver, node)
					.await?
					.map(|cid| DotnsAppRelease::Legacy { cid, owner: None }));
			},
			DotnsReleaseDeployment::Registry { registry, fixed_legacy_resolver } => {
				(registry, fixed_legacy_resolver)
			},
		};
		let base_resolver =
			required_view(&mut view, registry, DotnsRegistry::resolverCall { node }).await?;
		if !base_resolver.is_zero() {
			let root = optional_view(
				&mut view,
				base_resolver.into_array(),
				ContentResolver::textCall { node, key: "manifest".into() },
			)
			.await?;
			if let Some(root) = root.filter(|value| !value.is_empty()) {
				RootManifest::parse(&root).map_err(|error| DotnsReleaseError::Manifest {
					record: "root",
					reason: error.to_string(),
				})?;
				return versioned(&mut view, registry, node).await;
			}
			if let Some(cid) = read_cid(&mut view, base_resolver.into_array(), node).await? {
				let owner = read_owner(&mut view, registry, node).await?;
				return Ok(Some(DotnsAppRelease::Legacy { cid, owner }));
			}
		}
		let Some(fixed) = fixed_legacy.filter(|fixed| fixed != &base_resolver.into_array()) else {
			return Ok(None);
		};
		let Some(cid) = read_cid(&mut view, fixed, node).await? else { return Ok(None) };
		let owner = read_owner(&mut view, registry, node).await?;
		Ok(Some(DotnsAppRelease::Legacy { cid, owner }))
	}
}

async fn versioned(
	view: &mut impl AsyncFnMut([u8; 20], Vec<u8>) -> Result<Option<Vec<u8>>, String>,
	registry: [u8; 20],
	base: B256,
) -> Result<Option<DotnsAppRelease>, DotnsReleaseError> {
	let node = namehash_under(base.as_ref(), "app").into();
	let resolver = required_view(view, registry, DotnsRegistry::resolverCall { node }).await?;
	if resolver.is_zero() {
		return Ok(None);
	}
	let resolver = resolver.into_array();
	let executable_manifest =
		required_view(view, resolver, ContentResolver::textCall { node, key: "executable".into() })
			.await?;
	if executable_manifest.is_empty() {
		return Ok(None);
	}
	let app_version = app_release_version(&executable_manifest).map_err(|error| {
		DotnsReleaseError::Manifest { record: "executable", reason: error.to_string() }
	})?;
	let Some(cid) = read_cid(view, resolver, node).await? else { return Ok(None) };
	let owner = read_owner(view, registry, base).await?.ok_or(DotnsReleaseError::Owner)?;
	Ok(Some(DotnsAppRelease::Versioned { cid, owner, app_version, executable_manifest }))
}

async fn read_owner(
	view: &mut impl AsyncFnMut([u8; 20], Vec<u8>) -> Result<Option<Vec<u8>>, String>,
	registry: [u8; 20],
	node: B256,
) -> Result<Option<[u8; 20]>, DotnsReleaseError> {
	let owner = required_view(view, registry, DotnsRegistry::ownerCall { node }).await?;
	Ok((!owner.is_zero()).then(|| owner.into_array()))
}

async fn read_cid(
	view: &mut impl AsyncFnMut([u8; 20], Vec<u8>) -> Result<Option<Vec<u8>>, String>,
	resolver: [u8; 20],
	node: B256,
) -> Result<Option<String>, DotnsReleaseError> {
	let bytes: Bytes =
		required_view(view, resolver, ContentResolver::contenthashCall { node }).await?;
	if bytes.is_empty() {
		return Ok(None);
	}
	let cid_bytes = bytes.strip_prefix(&[0xe3, 0x01]).ok_or(DotnsReleaseError::Contenthash)?;
	let cid = cid::Cid::try_from(cid_bytes).map_err(|_| DotnsReleaseError::Contenthash)?;
	if cid.to_bytes() != cid_bytes {
		return Err(DotnsReleaseError::Contenthash);
	}
	Ok(Some(cid.to_string()))
}

async fn optional_view<Call: SolCall>(
	view: &mut impl AsyncFnMut([u8; 20], Vec<u8>) -> Result<Option<Vec<u8>>, String>,
	dest: [u8; 20],
	call: Call,
) -> Result<Option<Call::Return>, DotnsReleaseError> {
	let operation = Call::SIGNATURE;
	view(dest, call.abi_encode())
		.await
		.map_err(|reason| DotnsReleaseError::View { operation, reason })?
		.map(|bytes| {
			decode_view::<Call>(Ok(bytes))
				.map_err(|source| DotnsReleaseError::Decode { operation, source })
		})
		.transpose()
}

async fn required_view<Call: SolCall>(
	view: &mut impl AsyncFnMut([u8; 20], Vec<u8>) -> Result<Option<Vec<u8>>, String>,
	dest: [u8; 20],
	call: Call,
) -> Result<Call::Return, DotnsReleaseError> {
	optional_view(view, dest, call).await?.ok_or_else(|| DotnsReleaseError::View {
		operation: Call::SIGNATURE,
		reason: "view is not supported".into(),
	})
}

#[cfg(test)]
mod tests;
