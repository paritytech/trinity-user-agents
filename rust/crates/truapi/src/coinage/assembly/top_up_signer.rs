//! [`TopUpSigner`]: what signs a top-up.

use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use subxt::{
	config::substrate::SubstrateConfig,
	tx::Signer,
	utils::{AccountId32, MultiSignature},
};

use crate::host_logic::product_account::SR25519_SIGNING_CONTEXT;

/// Signs a top-up for the account that pays for it. The account's secrets never enter the
/// layer.
pub trait TopUpSigner: Send + Sync {
	/// The account that pays.
	fn account(&self) -> AccountId32;
	/// An sr25519 signature over `payload`, or none when the signer declines.
	fn sign(&self, payload: &[u8]) -> Option<[u8; 64]>;
}

/// Signs with a keypair that is held in memory: the one of a product account of
/// this wallet, or of a one-time account that the product handed over.
pub struct KeypairTopUpSigner(schnorrkel::Keypair);

impl KeypairTopUpSigner {
	/// Signs with `keypair`, whose account pays.
	pub fn new(keypair: schnorrkel::Keypair) -> Self {
		Self(keypair)
	}
}

impl TopUpSigner for KeypairTopUpSigner {
	fn account(&self) -> AccountId32 {
		AccountId32(self.0.public.to_bytes())
	}

	fn sign(&self, payload: &[u8]) -> Option<[u8; 64]> {
		Some(self.0.sign_simple(SR25519_SIGNING_CONTEXT, payload).to_bytes())
	}
}

/// A [`TopUpSigner`] as a signer of subxt, which cannot decline. So a declined signature is
/// remembered here, and the bytes built with it are discarded.
pub struct SubxtTopUpSigner {
	signer: Arc<dyn TopUpSigner>,
	declined: AtomicBool,
}

impl SubxtTopUpSigner {
	/// Signs through `signer`.
	pub fn new(signer: Arc<dyn TopUpSigner>) -> Self {
		Self { signer, declined: AtomicBool::new(false) }
	}

	/// Whether it declined a signature, so that the bytes are not signed.
	pub fn has_declined(&self) -> bool {
		self.declined.load(Ordering::SeqCst)
	}
}

impl Signer<SubstrateConfig> for SubxtTopUpSigner {
	fn account_id(&self) -> AccountId32 {
		self.signer.account()
	}

	fn sign(&self, payload: &[u8]) -> MultiSignature {
		match self.signer.sign(payload) {
			Some(signature) => MultiSignature::Sr25519(signature),
			None => {
				self.declined.store(true, Ordering::SeqCst);
				MultiSignature::Sr25519([0; 64])
			},
		}
	}
}
