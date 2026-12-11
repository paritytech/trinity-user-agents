//! Bandersnatch ring-VRF operations, from `truapi-verifiable`.
//!
//! Native builds link it. The browser core loads it as a WASM module of its
//! own, published in the same directory as the core's, once a pairing session connects or when
//! a call first needs a ring-VRF key, whichever comes first: it carries
//! `verifiable`, whose ring prover compiles in 4.5 MiB of powers of tau.

use parity_scale_codec::{Decode, DecodeAll};

use crate::host_internal::sso_messages::RingVrfError;
#[cfg(target_arch = "wasm32")]
use crate::runtime_environment::{self, RuntimeEnvironmentError};

#[cfg(not(target_arch = "wasm32"))]
use truapi_verifiable as module;

/// Ring domain size 2^11, for on-chain ring exponent 9. `prove` takes the
/// size, as `RingDomainSize::value` gives it, not the power.
pub const DOMAIN_2E11: u32 = 1 << 11;
/// Ring domain size 2^12, for on-chain ring exponent 10.
pub const DOMAIN_2E12: u32 = 1 << 12;
/// Ring domain size 2^16, for on-chain ring exponent 14.
pub const DOMAIN_2E16: u32 = 1 << 16;

/// Ring-VRF operations, from [`load`].
pub struct Vrf(());

/// Ring-VRF operations, which native builds link in.
#[cfg(not(target_arch = "wasm32"))]
pub async fn load() -> Result<Vrf, RingVrfError> {
	Ok(Vrf(()))
}

/// Native builds link the operations in, so there is nothing to prefetch.
#[cfg(not(target_arch = "wasm32"))]
pub fn prefetch(_spawner: &crate::Spawner) {}

#[cfg(target_arch = "wasm32")]
pub use module::{load, prefetch};

/// The ring member for `entropy`, loading the operations first.
#[cfg(feature = "test-host")]
#[uniffi::export]
pub async fn ring_vrf_member(entropy: &[u8; 32]) -> Result<[u8; 32], RingVrfError> {
	load().await?.member(entropy)
}

impl Vrf {
	/// The ring member, a 32-byte public key, for `entropy`.
	pub fn member(&self, entropy: &[u8; 32]) -> Result<[u8; 32], RingVrfError> {
		#[cfg(not(target_arch = "wasm32"))]
		let encoded = module::member(entropy);
		#[cfg(target_arch = "wasm32")]
		let encoded = runtime_environment::host()
			.map_err(host_error)?
			.vrf_member(entropy.to_vec())
			.map_err(host_error)?;
		answer(&encoded)
	}

	/// A signature over `message` with the key for `entropy`.
	pub fn sign(&self, entropy: &[u8; 32], message: &[u8]) -> Result<Vec<u8>, RingVrfError> {
		#[cfg(not(target_arch = "wasm32"))]
		let encoded = module::sign(entropy, message);
		#[cfg(target_arch = "wasm32")]
		let encoded = runtime_environment::host()
			.map_err(host_error)?
			.vrf_sign(entropy.to_vec(), message.to_vec())
			.map_err(host_error)?;
		answer(&encoded)
	}

	/// The alias of the key for `entropy` in `context`.
	pub fn alias(&self, entropy: &[u8; 32], context: &[u8]) -> Result<[u8; 32], RingVrfError> {
		#[cfg(not(target_arch = "wasm32"))]
		let encoded = module::alias(entropy, context);
		#[cfg(target_arch = "wasm32")]
		let encoded = runtime_environment::host()
			.map_err(host_error)?
			.vrf_alias(entropy.to_vec(), context.to_vec())
			.map_err(host_error)?;
		answer(&encoded)
	}

	/// Prove, with the key for `entropy`, that `member` belongs to the ring
	/// `members` of the ring domain of size `domain`, in `context`. Returns the
	/// encoded proof and the member's alias in that context.
	pub fn prove(
		&self,
		entropy: &[u8; 32],
		domain: u32,
		member: &[u8; 32],
		members: &[[u8; 32]],
		context: &[u8],
		message: &[u8],
	) -> Result<(Vec<u8>, [u8; 32]), RingVrfError> {
		#[cfg(not(target_arch = "wasm32"))]
		let encoded = module::prove(entropy, domain, member, &members.concat(), context, message);
		#[cfg(target_arch = "wasm32")]
		let encoded = runtime_environment::host()
			.map_err(host_error)?
			.vrf_prove(
				entropy.to_vec(),
				domain,
				member.to_vec(),
				members.concat(),
				context.to_vec(),
				message.to_vec(),
			)
			.map_err(host_error)?;
		answer(&encoded)
	}

	/// Like [`Self::prove`], but one proof covers every context of
	/// `contexts`. Returns the encoded proof and the member's alias in each
	/// context, in their order.
	pub fn prove_multi_context(
		&self,
		entropy: &[u8; 32],
		domain: u32,
		member: &[u8; 32],
		members: &[[u8; 32]],
		contexts: &[[u8; 32]],
		message: &[u8],
	) -> Result<(Vec<u8>, Vec<[u8; 32]>), RingVrfError> {
		#[cfg(not(target_arch = "wasm32"))]
		let encoded = module::prove_multi_context(
			entropy,
			domain,
			member,
			&members.concat(),
			&contexts.concat(),
			message,
		);
		#[cfg(target_arch = "wasm32")]
		let encoded = runtime_environment::host()
			.map_err(host_error)?
			.vrf_prove_multi_context(
				entropy.to_vec(),
				domain,
				member.to_vec(),
				members.concat(),
				contexts.concat(),
				message.to_vec(),
			)
			.map_err(host_error)?;
		answer(&encoded)
	}
}

#[cfg(target_arch = "wasm32")]
fn host_error(error: RuntimeEnvironmentError) -> RingVrfError {
	RingVrfError::Unknown { reason: error.to_string() }
}

/// A `truapi-verifiable` answer: `Result<T, String>`, SCALE-encoded.
fn answer<T: Decode>(encoded: &[u8]) -> Result<T, RingVrfError> {
	Result::<T, String>::decode_all(&mut &encoded[..])
		.map_err(|error| RingVrfError::Unknown {
			reason: format!("undecodable ring-VRF answer: {error}"),
		})?
		.map_err(|reason| RingVrfError::Unknown { reason })
}

#[cfg(target_arch = "wasm32")]
mod module {
	use super::Vrf;

	use futures::lock::Mutex;
	use sha2::{Digest, Sha256};
	use std::sync::LazyLock;

	use crate::{host_internal::sso_messages::RingVrfError, runtime_environment};

	/// SHA-256 of the module `make wasm` built beside this core, the only one
	/// it loads.
	const PINNED: Option<&str> = option_env!("TRUAPI_VERIFIABLE_SHA256");

	/// Whether the module has started, behind an async lock so concurrent
	/// calls wait on one load.
	static STARTED: LazyLock<Mutex<bool>> = LazyLock::new(Default::default);

	/// Ring-VRF operations, loading the module on first use. A failed load is
	/// not remembered, so a later call tries again.
	pub async fn load() -> Result<Vrf, RingVrfError> {
		let mut started = STARTED.lock().await;
		if !*started {
			start_module().await?;
			*started = true;
		}
		Ok(Vrf(()))
	}

	/// Load the module in the background, so a later call does not wait on
	/// it. A call made while it loads waits on this load instead of starting
	/// another.
	pub fn prefetch(spawner: &crate::Spawner) {
		spawner.spawn(async {
			if let Err(error) = load().await {
				tracing::warn!(%error, "truapi-verifiable prefetch failed");
			}
		});
	}

	async fn start_module() -> Result<(), RingVrfError> {
		let pinned = PINNED.ok_or_else(|| RingVrfError::Unknown {
			reason: "this core was built without truapi-verifiable".to_owned(),
		})?;
		let host = runtime_environment::host().map_err(super::host_error)?;
		let wasm = host.read_vrf_module().await.map_err(super::host_error)?;
		if hex::encode(Sha256::digest(&wasm)) != pinned {
			return Err(RingVrfError::Unknown {
				reason: "truapi-verifiable is not the build this core pins".to_owned(),
			});
		}
		host.start_vrf_module(wasm).await.map_err(super::host_error)
	}
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
