//! Doubles for a product domain's tests: a signer whose session a test
//! switches, and an Asset Hub that builds offline.

use std::sync::{Arc, Mutex};

use subxt::{tx::Signer, utils::AccountId32};
use truapi::latest::ProductAccountId;

use super::signer::ProductSigner;
use crate::{
	chain::{ExtrinsicService, Node, extrinsic_service_over_node},
	host_internal::extrinsic::Sr25519Signer,
	runtime::AuthorityError,
};

/// The Asset Hub metadata the offline node serves.
const ASSET_HUB_METADATA: &[u8] = include_bytes!(concat!(
	env!("CARGO_MANIFEST_DIR"),
	"/tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale"
));

/// The Asset Hub pipeline the native hosts build, signed by
/// `VerifyMultiSignature`.
const ASSET_HUB_PIPELINE: u8 = 1;

/// What the signer holds now.
#[derive(Clone, Copy, Debug)]
pub enum Session {
	/// The wallet whose product keys derive from this seed.
	Wallet(u8),
	/// No wallet is signed in.
	SignedOut,
	/// The signing host is gone.
	Dropped,
}

/// Signs with keys of the wallet a test chose, or fails as the real signer
/// does without one.
pub struct SwitchableSigner {
	session: Mutex<Session>,
}

impl SwitchableSigner {
	/// A signer in `session`.
	pub fn new(session: Session) -> Arc<Self> {
		Arc::new(Self { session: Mutex::new(session) })
	}

	/// Moves the signer to `session`, as a wallet switch or a sign-out does.
	pub fn switch_to(&self, session: Session) {
		*self.session.lock().unwrap() = session;
	}
}

/// The key wallet `seed` signs every product account's calls with.
pub fn wallet_signer(seed: u8) -> Sr25519Signer {
	let keypair = schnorrkel::MiniSecretKey::from_bytes(&[seed; 32])
		.expect("32 bytes are a mini secret")
		.expand_to_keypair(schnorrkel::ExpansionMode::Ed25519);
	Sr25519Signer::from_keypair(&keypair)
}

/// The account wallet `seed` derives for every product account.
pub fn wallet_account(seed: u8) -> AccountId32 {
	wallet_signer(seed).account_id()
}

impl ProductSigner for SwitchableSigner {
	fn product_signer(&self, _origin: &ProductAccountId) -> Result<Sr25519Signer, AuthorityError> {
		match *self.session.lock().unwrap() {
			Session::Wallet(seed) => Ok(wallet_signer(seed)),
			Session::SignedOut => Err(AuthorityError::Disconnected),
			Session::Dropped => Err(AuthorityError::Unavailable { reason: "dropped".into() }),
		}
	}
}

/// An extrinsic service over an offline Asset Hub whose finalized head is
/// block 4.
pub fn offline_asset_hub() -> Arc<ExtrinsicService> {
	let mut node = Node::new(4, 6);
	node.metadata = ASSET_HUB_METADATA;
	Arc::new(extrinsic_service_over_node(node, ASSET_HUB_PIPELINE))
}
