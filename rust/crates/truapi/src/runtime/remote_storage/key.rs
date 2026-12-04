//! [`RemoteStorageKey`]: the key of the account that owns a product's bucket.

use schnorrkel::{ExpansionMode, Keypair, MiniSecretKey};

use crate::{
	host_internal::extrinsic::Sr25519Signer,
	host_logic::{keyed_hash::blake2b_256_keyed, product_account::SR25519_SIGNING_CONTEXT},
	product_id::ProductId,
};

/// Domain separator that keys the user's remote storage seed from the root
/// entropy source, apart from every other key derived from it.
const REMOTE_STORAGE_CONTEXT: &[u8] = b"truapi-remote-storage-key/user";

/// Domain separator that keys a product's encryption key from its account
/// seed, apart from the account key itself.
const ENCRYPTION_CONTEXT: &[u8] = b"truapi-remote-storage-key/encryption";

/// The sr25519 key of the account that owns one product's bucket, signs its
/// agreements and checkpoints, and authenticates its provider requests.
///
/// It comes from the session's root entropy source, which both host roles
/// hold and no product can reach, and from the product's id. So every device
/// of the user derives the same account for a product, and finds the same
/// bucket, while two products get unrelated accounts. Products never see it.
///
/// It also carries the key every file and directory of the product is
/// encrypted with, on every backend.
pub struct RemoteStorageKey {
	keypair: Keypair,
	encryption_key: [u8; 32],
}

impl RemoteStorageKey {
	/// The key of `product_id` under the session's root entropy source.
	pub fn from_root_entropy_source(
		root_entropy_source: &[u8; 32],
		product_id: &ProductId,
	) -> Self {
		let user_seed = blake2b_256_keyed(root_entropy_source, REMOTE_STORAGE_CONTEXT);
		let seed = blake2b_256_keyed(product_id.as_str().as_bytes(), &user_seed);
		let keypair = MiniSecretKey::from_bytes(&seed)
			.expect("a 32-byte seed is a mini secret key")
			.expand_to_keypair(ExpansionMode::Ed25519);
		let encryption_key = blake2b_256_keyed(ENCRYPTION_CONTEXT, &seed);
		Self { keypair, encryption_key }
	}

	/// The symmetric key the product's files and directories are encrypted
	/// with. Every device of the user derives the same one.
	pub fn encryption_key(&self) -> &[u8; 32] {
		&self.encryption_key
	}

	/// The account id, the sr25519 public key.
	pub fn account_id(&self) -> [u8; 32] {
		self.keypair.public.to_bytes()
	}

	/// The account's sr25519 signature over `message`, as a substrate account
	/// signs raw bytes.
	pub fn sign(&self, message: &[u8]) -> [u8; 64] {
		self.keypair.sign_simple(SR25519_SIGNING_CONTEXT, message).to_bytes()
	}

	/// A signer for the account's extrinsics. Callers must not store it.
	pub fn signer(&self) -> Sr25519Signer {
		Sr25519Signer::from_keypair(&self.keypair)
	}
}
