//! [`Funding`]: what signs a top-up.

use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use subxt::{
	config::substrate::SubstrateConfig,
	tx::Signer,
	utils::{AccountId32, MultiSignature},
};

/// Signs a top-up for its funding account. The account's secrets never
/// enter the layer (G1 invariant 6).
pub trait Funding: Send + Sync {
	/// The account that pays.
	fn account(&self) -> [u8; 32];
	/// An sr25519 signature over `payload`, or none when the signer declines.
	fn sign(&self, payload: &[u8]) -> Option<[u8; 64]>;
}

/// A funding account whose keypair is held in memory: a product account of
/// this wallet, or a one-time account the product handed over.
pub struct KeypairFunding(pub schnorrkel::Keypair);

impl Funding for KeypairFunding {
	fn account(&self) -> [u8; 32] {
		self.0.public.to_bytes()
	}

	fn sign(&self, payload: &[u8]) -> Option<[u8; 64]> {
		Some(self.0.sign_simple(b"substrate", payload).to_bytes())
	}
}

/// A funding capability as a subxt signer. A declined signature is
/// recorded, and the bytes built with it are discarded.
pub struct FundingSigner {
	funding: Arc<dyn Funding>,
	declined: AtomicBool,
}

impl FundingSigner {
	/// Signs through `funding`.
	pub fn new(funding: Arc<dyn Funding>) -> Self {
		Self { funding, declined: AtomicBool::new(false) }
	}

	/// Whether it declined a signature, so that the bytes are not signed.
	pub fn has_declined(&self) -> bool {
		self.declined.load(Ordering::SeqCst)
	}
}

impl Signer<SubstrateConfig> for FundingSigner {
	fn account_id(&self) -> AccountId32 {
		AccountId32(self.funding.account())
	}

	fn sign(&self, payload: &[u8]) -> MultiSignature {
		match self.funding.sign(payload) {
			Some(signature) => MultiSignature::Sr25519(signature),
			None => {
				self.declined.store(true, Ordering::SeqCst);
				MultiSignature::Sr25519([0; 64])
			},
		}
	}
}
