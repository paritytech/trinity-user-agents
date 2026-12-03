use parity_scale_codec::{Decode, Encode};

use crate::v01::{ProductAccountId, TxPayloadExtension};

/// Transaction payload for a product account.
///
/// Contains everything the host needs to construct a signed extrinsic.
/// The signer is a [`ProductAccountId`]; the host resolves the
/// corresponding key pair through its account management layer.
///
/// v0.3 drops v0.2's `contacts`: the host resolved each declared handle to an
/// account before signing, and the signed transaction carried those accounts
/// back, so a product learned the account of every contact it paid. The call is
/// now signed exactly as given.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct ProductAccountTxPayload {
	/// Product account that will sign the transaction.
	pub signer: ProductAccountId,
	/// Chain where the transaction will execute.
	pub genesis_hash: [u8; 32],
	/// SCALE-encoded Call data.
	pub call_data: Vec<u8>,
	/// Transaction extensions supplied by the caller.
	pub extensions: Vec<TxPayloadExtension>,
	/// Version of the transaction extensions in `extensions`, as the runtime
	/// numbers them.
	pub tx_ext_version: u8,
}
