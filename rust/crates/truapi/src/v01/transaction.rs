use parity_scale_codec::{Decode, Encode};

use crate::v01::contacts::ContactHandle;

use super::ProductAccountId;

/// A signed extension for a transaction payload.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct TxPayloadExtension {
	/// Extension name (e.g., `"CheckSpecVersion"`).
	pub id: String,
	/// SCALE-encoded extra data (in extrinsic body).
	pub extra: Vec<u8>,
	/// SCALE-encoded implicit data (signed, not in body).
	pub additional_signed: Vec<u8>,
}

/// Transaction payload for a product account.
///
/// Contains everything the host needs to construct a signed extrinsic.
/// The signer is a [`ProductAccountId`]; the host resolves the
/// corresponding key pair through its account management layer.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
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
	/// Contact handles the caller declared. Deprecated: the host ignores them
	/// and signs the call as given. v0.3 drops the field.
	pub contacts: Vec<ContactHandle>,
}

/// Transaction payload for a legacy (non-product) account.
///
/// Identical to [`ProductAccountTxPayload`] except the signer is a raw
/// 32-byte account identifier.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct LegacyAccountTxPayload {
	/// Raw 32-byte public key of the legacy account.
	pub signer: [u8; 32],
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

/// Transaction creation error.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum HostCreateTransactionError {
	/// Payload could not be deserialized.
	FailedToDecode,
	/// User rejected.
	Rejected,
	/// Unsupported payload version or extension.
	NotSupported {
		/// Unsupported payload or extension reason.
		reason: String,
	},
	/// Not authenticated.
	PermissionDenied,
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
	/// Deprecated: the host ignores the `contacts` a caller declares, so no
	/// call fails with this.
	UnknownContact,
}

/// What authorizes every attempt of a durable call, and so which extensions
/// the host sets on it.
///
/// New origins are appended as variants under a new request version, and a
/// host that does not know a variant refuses it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum TransactionOrigin {
	/// Signed by a product account of the caller.
	ProductAccount(ProductAccountId),
}

/// The caller's name for a durable transaction.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct DurableTransactionName {
	/// The caller's name for transactions it reads together. At most 64 bytes
	/// of UTF-8, without "/".
	pub group: String,
	/// The caller's name for this transaction within `group`. Unique per
	/// product across chains. At most 64 bytes of UTF-8, without "/".
	pub key: String,
}

/// When the host builds another attempt of a call.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RetryRules {
	/// Attempts after the first one, from 1 to 4.
	pub max_retries: u8,
	/// Unix time in milliseconds. The host builds no attempt after it.
	pub deadline: Option<u64>,
	/// The failures that start another attempt.
	pub retry_on: RetryableFailures,
}

/// The failures a call is retried after. A call that dispatched and failed is
/// never retried.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RetryableFailures {
	/// The era ended and no block included the attempt. Nothing took effect
	/// and nobody paid a fee.
	pub expired: bool,
	/// The node refused the attempt. The next attempt takes a fresh nonce.
	pub rejected: bool,
}

/// A call for the host to build, sign, broadcast and retry.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HostCreateAndSubmitTransactionRequest {
	/// The caller's name for the transaction.
	pub name: DurableTransactionName,
	/// What authorizes every attempt.
	pub origin: TransactionOrigin,
	/// Chain the transaction executes on.
	pub genesis_hash: [u8; 32],
	/// SCALE-encoded call of the chain.
	pub call_data: Vec<u8>,
	/// When the host builds another attempt.
	pub retry_rules: RetryRules,
}

/// Why a call was not taken.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum HostCreateAndSubmitTransactionError {
	/// No user is signed in, or the caller may not use the origin.
	PermissionDenied,
	/// The user declined the call.
	Rejected,
	/// The host does not take calls on this chain.
	UnsupportedChain,
	/// The chain stayed unreachable, so the host could not decode the call.
	ChainUnavailable {
		/// Why the chain could not be read.
		reason: String,
	},
	/// The call does not decode against the chain's metadata.
	FailedToDecode,
	/// The caller already used this key in this group.
	AlreadySubmitted,
	/// A field is out of range.
	InvalidRequest {
		/// The field and the shape it should have.
		reason: String,
	},
	/// The product has as many live transactions as the host allows.
	TooManyLiveTransactions {
		/// How many live transactions a product may have.
		limit: u32,
	},
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}
