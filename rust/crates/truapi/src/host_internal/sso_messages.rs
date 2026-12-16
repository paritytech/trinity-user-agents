//! SCALE codecs for host-papp SSO session-channel messages.
//!
//! These are the encrypted payloads carried inside statement-store
//! `SsoStatementData::Request` / `Response` frames. A pairing host sends a
//! request with [`RemoteMessage::request`]; each wire response carries a
//! [`Response`] envelope. Annotated handler signatures pair requests with their
//! response variants (see `sso::wire`).
//! The encrypted statement envelope and message identifiers are specified in
//! host-spec:
//! <https://github.com/paritytech/host-spec/blob/adb3989208ae1c2107dbf0159611353e6989422c/spec/B-inter-host.md?plain=1#L151-L183>
//! The baseline remote message catalog is specified in host-spec:
//! <https://github.com/paritytech/host-spec/blob/adb3989208ae1c2107dbf0159611353e6989422c/spec/B-inter-host.md?plain=1#L194-L208>
//! Deployed extension variants are tracked as a host-spec divergence:
//! <https://github.com/paritytech/host-spec/blob/adb3989208ae1c2107dbf0159611353e6989422c/divergences.md?plain=1#L26-L33>
//! Field order and enum variant order are kept wire-compatible with
//! `@novasamatech/host-papp` 0.8.11:
//! <https://github.com/paritytech/triangle-js-sdks/blob/afb26e2c78bf1134886c1248c1bf2b6b4dc1fce9/packages/host-papp/src/sso/sessionManager/scale/remoteMessage.ts>
//! <https://github.com/paritytech/triangle-js-sdks/blob/afb26e2c78bf1134886c1248c1bf2b6b4dc1fce9/packages/host-papp/src/sso/sessionManager/scale/signing.ts>
//! <https://github.com/paritytech/triangle-js-sdks/blob/afb26e2c78bf1134886c1248c1bf2b6b4dc1fce9/packages/host-papp/src/sso/sessionManager/scale/ringVrf.ts>
//! <https://github.com/paritytech/triangle-js-sdks/blob/afb26e2c78bf1134886c1248c1bf2b6b4dc1fce9/packages/host-papp/src/sso/sessionManager/scale/resourceAllocation.ts>
//! <https://github.com/paritytech/triangle-js-sdks/blob/afb26e2c78bf1134886c1248c1bf2b6b4dc1fce9/packages/host-papp/src/sso/sessionManager/scale/createTransaction.ts>

use core::fmt;
use zeroize::Zeroizing;

use parity_scale_codec::{Decode, Encode};
use truapi::{
	latest::{
		AllocatableResource, HonourAction, HonourSubject, HostAccountCreateProofResponse,
		HostAccountGetAliasResponse, HostAccountSignVrfError, HostHonourStatusSubscribeItem,
		HostSignPayloadRequest, HostSignPayloadResponse, HostSignRawRequest,
		LegacyAccountTxPayload, ProductAccountId, ProductAccountTxPayload, RawPayload,
		RegisteredRingVrfKey, TxPayloadExtension, VrfSignature,
	},
	v01,
};

#[cfg(test)]
use crate::host_logic::{
	sso::pairing::encrypt_session_statement_data_with_nonce, x25519_seal::AEAD_NONCE_LEN,
};
use crate::{
	host_logic::{
		session::SsoSessionInfo,
		sso::pairing::{
			SsoStatementData, decrypt_session_statement_data, encrypt_session_statement_data,
			peer_response_channel,
		},
		statement_store::{
			build_signed_session_request_statement, build_signed_statement,
			decode_verified_statement_data, statement_expiry_elapsed,
		},
	},
	platform::ProductId,
	unix_time::current_unix_secs,
};

pub mod v1;

/// Transport-level acknowledgement code for an SSO session statement.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode, derive_more::Display)]
pub enum SsoResponseCode {
	/// The request statement was decrypted and decoded.
	#[codec(index = 0)]
	#[display("success")]
	Success,
	/// The request statement could not be decrypted.
	#[codec(index = 1)]
	#[display("decryptionFailed")]
	DecryptionFailed,
	/// The request statement decrypted but its messages could not be decoded.
	#[codec(index = 2)]
	#[display("decodingFailed")]
	DecodingFailed,
}

impl TryFrom<u8> for SsoResponseCode {
	type Error = ();

	fn try_from(value: u8) -> Result<Self, Self::Error> {
		match value {
			0 => Ok(Self::Success),
			1 => Ok(Self::DecryptionFailed),
			2 => Ok(Self::DecodingFailed),
			_ => Err(()),
		}
	}
}

/// Top-level remote message sent over the encrypted SSO channel.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RemoteMessage {
	/// Correlation id used to match signing-host responses to pairing-host requests.
	pub message_id: String,
	/// Versioned remote message body.
	pub data: RemoteMessageData,
}

/// Versioned remote message body.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteMessageData {
	/// Version 1 of the remote message catalog.
	V1(v1::RemoteMessage),
}

/// A response payload addressed to the request it answers.
///
/// SCALE encodes the correlation id before the payload for every response variant.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct Response<P> {
	/// `message_id` of the request being answered.
	pub responding_to: String,
	/// The operation's result, without transport metadata.
	pub payload: P,
}

/// A product's canonical request payload and the identity of its caller.
///
/// SCALE encodes the caller followed directly by the payload fields.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ProductRequest<P> {
	/// Product making the request.
	pub calling_product_id: ProductId,
	/// Canonical payload sent to the signing host.
	pub payload: P,
}

/// Signing request flavor sent to the signing host.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum SignRequest {
	/// Sign a full Substrate extrinsic payload.
	Payload(Box<HostSignPayloadRequest>),
	/// Sign raw bytes or a string message.
	Raw(HostSignRawRequest),
	/// Temporary unwatermarked product signing (#612). Appended so existing
	/// signing requests keep their SCALE discriminants and semantics.
	RawUnwatermarkedDeprecated(HostSignRawRequest),
	/// Temporary unwatermarked legacy signing (#612). Older peers reject this
	/// variant rather than silently signing a different, watermarked payload.
	RawWithLegacyAccountUnwatermarkedDeprecated(SignRawWithLegacyAccountRequest),
}

/// Request sent when a product asks the paired signing host to sign raw data with a
/// user-imported legacy account.
///
/// Unlike product-account signing, the signer is the raw account id selected
/// from the user's legacy accounts.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct SignRawWithLegacyAccountRequest {
	/// Legacy account that signs the payload.
	pub account: [u8; 32],
	/// Raw bytes or string message to sign.
	pub data: RawPayload,
}

/// Response returned by the signing host for a product-account signing request.
///
/// Decoded from [`v1::RemoteMessage::SignResponse`] while the runtime is waiting
/// for a matching SSO remote message id.
pub type SignResponse = Result<HostSignPayloadResponse, String>;

/// Response returned by the signing host for a legacy-account raw signing request.
///
/// Decoded from [`v1::RemoteMessage::SignRawWithLegacyAccountResponse`] and mapped back to
/// the public raw-signing response shape.
pub type SignRawWithLegacyAccountResponse = Result<Vec<u8>, String>;

/// RFC-0023 VRF-signing response returned by the Account Holder.
pub type SignVrfResponse = Result<VrfSignature, HostAccountSignVrfError>;

/// Failure returned by the Account Holder for RFC-0024 ring-VRF operations.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode, derive_more::Display)]
pub enum RingVrfError {
	/// The `RingLocation` did not resolve to a known ring.
	RingNotFound,
	/// The registered member key is not a member of the requested ring.
	NotMember,
	/// The requested key handle is not registered.
	KeyNotRegistered,
	/// The requested key handle is not registered for the requested ring.
	KeyNotInRing,
	/// The foreign key owner has not allowlisted the caller.
	NotAllowlisted,
	/// User or Account Holder rejected the request.
	Rejected,
	/// Catch-all failure, carrying a diagnostic reason.
	#[display("Unknown: {reason}")]
	Unknown {
		/// Diagnostic failure description.
		reason: String,
	},
}

/// Response returned by the Account Holder for a ring-VRF alias request.
pub type GetAccountAliasResponse = Result<HostAccountGetAliasResponse, RingVrfError>;

/// Response returned by the Account Holder for key registration.
pub type RegisterRingVrfKeyResponse = Result<[u8; 32], RingVrfError>;

/// Response returned by the Account Holder for registry listing.
pub type ListRingVrfKeysResponse = Result<Vec<RegisteredRingVrfKey>, RingVrfError>;

/// Response returned by the Account Holder for direct ring-VRF signing.
pub type RingVrfSignResponse = Result<Vec<u8>, RingVrfError>;

/// Response returned by the Account Holder for a ring-VRF proof request.
pub type CreateAccountProofResponse = Result<HostAccountCreateProofResponse, RingVrfError>;

/// An Honour vote or clear that a product submits through the Account Holder.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HonourOperation {
	/// The subject the vote or clear is on.
	pub subject: HonourSubject,
	/// What it does.
	pub action: HonourAction,
}

/// Why the Account Holder did not submit an Honour vote or clear, or cannot
/// report its status.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode, derive_more::Display)]
pub enum HonourError {
	/// The subject breaks a rule of [`HonourSubject`].
	InvalidSubject,
	/// A vote or clear on the subject or on its point has no final status.
	InProgress,
	/// The user declined.
	Declined,
	/// The user has a vote on the subject in the requested direction.
	AlreadyVoted,
	/// The user's vote is in the other direction and its point is frozen.
	#[display("ChangeTooSoon until {available_at}")]
	ChangeTooSoon {
		/// When the point can move, in seconds since the Unix epoch.
		available_at: u64,
	},
	/// Every point is frozen or used by a vote in progress.
	#[display("NoPointAvailable until {available_at}")]
	NoPointAvailable {
		/// When the first point is free, in seconds since the Unix epoch.
		available_at: u64,
	},
	/// The user has no vote on the subject to clear.
	NotVoted,
	/// The point with the vote is frozen.
	#[display("ClearTooSoon until {available_at}")]
	ClearTooSoon {
		/// When the point can be cleared, in seconds since the Unix epoch.
		available_at: u64,
	},
	/// The user is not a full person.
	NotEligible,
	/// The Account Holder cannot read the People chain, or cannot register the
	/// transaction within 2 minutes of the user's confirmation.
	Unreachable,
	/// The Account Holder cannot serve the request: its People chain has no
	/// `Honour` pallet or, for a clear, no `clear` call; it runs without a
	/// durable engine or as a wasm32 build; or its app lacks Honour support.
	Unsupported,
	/// The Account Holder failed unexpectedly.
	#[display("HostFailure: {reason}")]
	HostFailure {
		/// Diagnostic failure description.
		reason: String,
	},
}

/// Response returned by the Account Holder for an Honour vote or clear.
pub type HonourResponse = Result<(), HonourError>;

/// Requests the status of the latest Honour vote or clear on a subject from
/// the calling product. The Account Holder answers with the current status
/// instead of waiting for a change, so a paired host sends the query again to
/// follow it. A query made between a confirmation and its registration waits
/// for the registration.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HonourStatusQuery {
	/// The subject the vote or clear is on.
	pub subject: HonourSubject,
}

/// Response returned by the Account Holder for an Honour status query.
pub type HonourStatusResponse = Result<HostHonourStatusSubscribeItem, HonourError>;

/// Request sent when a product asks the signing host to allocate SSO-backed
/// resources.
///
/// Used by `ResourceAllocation::request` for capabilities from
/// `docs/rfcs/0010-allowance.md`, such as statement-store allowance and
/// auto-signing material.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ResourceAllocationRequest {
	/// Product id the allocation is requested for.
	pub calling_product_id: ProductId,
	/// Resources to allocate; outcomes come back in the same order.
	pub resources: Vec<AllocatableResource>,
	/// Policy applied when an allocation already exists for this product.
	pub on_existing: OnExistingAllowancePolicy,
}

/// Signing-host policy for already-existing resource allowance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub enum OnExistingAllowancePolicy {
	/// Return the existing allocation unchanged; allocate only if none exists.
	Ignore,
	/// Assign one additional slot to the existing allowance account.
	Increase,
}

/// Response returned by the signing host for a resource-allocation request.
pub type ResourceAllocationResponse = Result<Vec<SsoAllocationOutcome>, String>;

/// Per-resource allocation result from the signing host.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum SsoAllocationOutcome {
	/// Resource granted, carrying the allocated material.
	Allocated(SsoAllocatedResource),
	/// User or signing host declined this resource.
	Rejected,
	/// Signing host cannot currently grant this resource.
	NotAvailable,
}

/// Resource material allocated by the signing host.
///
/// Its `&'static str` form is a stable, non-secret discriminant for errors
/// and logs; `Debug` prints only that, so key material never reaches a log.
#[derive(Clone, PartialEq, Eq, Encode, Decode, strum::IntoStaticStr)]
#[strum(serialize_all = "kebab-case")]
pub enum SsoAllocatedResource {
	/// Statement Store slot allowance material.
	StatementStoreAllowance {
		/// Private key of the allowance account assigned to the slot.
		slot_account_key: Vec<u8>,
	},
	/// Bulletin chain slot allowance material.
	BulletinAllowance {
		/// Private key of the allowance account assigned to the slot.
		slot_account_key: Vec<u8>,
	},
	/// Smart-contract allowance carries no key material.
	SmartContractAllowance,
	/// Auto-signing material for the product subtree.
	AutoSigning {
		/// Private key of the product subtree root.
		product_root_private_key: [u8; 64],
		/// Entropy of the product's ring-VRF domain.
		ring_vrf_domain_entropy: [u8; 32],
	},
	/// Product account was registered as the current Statement Store slot target.
	ProductStatementStoreAllowance,
}

impl fmt::Debug for SsoAllocatedResource {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.into())
	}
}

/// A pairing host withdrawing a request it published and no longer waits on.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct Withdrawal {
	/// `message_id` of the withdrawn request.
	pub message_id: String,
}

/// A pairing host replacing its session keys with new ones.
///
/// Sent over the session it replaces. `signature` is the new statement key's
/// sr25519 signature, under the `substrate` signing context, over
/// [`RotateSessionRequest::signed_payload`]: the SCALE encoding of the tuple
/// (`b"truapi:rotate-session"` as a byte slice, so with its compact length
/// prefix, the replaced statement account id, `statement_account_id`,
/// `encryption_public_key`). Naming the replaced key keeps the request from
/// moving another session.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct RotateSessionRequest {
	/// The pairing host's new statement-store account id.
	pub statement_account_id: [u8; 32],
	/// The pairing host's new X25519 public key.
	pub encryption_public_key: [u8; 32],
	/// The new statement key's signature over the signed payload.
	pub signature: [u8; 64],
}

/// Prefix of the bytes a [`RotateSessionRequest`] signature covers.
const ROTATE_SESSION_SIGNING_PREFIX: &[u8] = b"truapi:rotate-session";

impl RotateSessionRequest {
	/// The bytes the new statement key signs to replace the session whose
	/// statement account id is `replaces`.
	pub fn signed_payload(
		replaces: [u8; 32],
		statement_account_id: [u8; 32],
		encryption_public_key: [u8; 32],
	) -> Vec<u8> {
		(ROTATE_SESSION_SIGNING_PREFIX, replaces, statement_account_id, encryption_public_key)
			.encode()
	}
}

/// Why a signing host did not move a session to the requested keys.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode, derive_more::Display)]
pub enum RotateSessionError {
	/// This signing host keeps serving the keys it paired with.
	#[codec(index = 0)]
	#[display("signing host does not change session keys")]
	Unsupported,
	/// Another change of this session was served first, so the requesting
	/// keys no longer belong to it.
	#[codec(index = 1)]
	#[display("session keys were already replaced")]
	Replaced,
	/// Any other refusal.
	#[codec(index = 2)]
	#[display("{reason}")]
	Rejected {
		/// Human-readable refusal reason.
		reason: String,
	},
}

/// Signing host's answer to a [`RotateSessionRequest`]: `Ok` once it serves
/// the new keys.
pub type RotateSessionResponse = Result<(), RotateSessionError>;

/// Consent-free request for `//product//{product_id}`'s sr25519 public key.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ProductSubtreeRequest {
	/// DotNS product identifier whose hard subtree is requested.
	pub product_id: ProductId,
}

/// Account Holder response carrying a product subtree public key.
pub type ProductSubtreeResponse = Result<[u8; 32], String>;
/// Exact unsigned Statement Store payload to sign with a product-derived account.
///
/// The signing host validates the payload as canonical unsigned statement
/// fields before signing, so this cannot become a generic signing oracle.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct StatementStoreProductSignRequest {
	/// Product making the request.
	pub calling_product_id: ProductId,
	/// Product account that signs the statement payload.
	pub account: v01::ProductAccountId,
	/// Exact unsigned statement fields, without their SCALE vector prefix.
	pub payload: Vec<u8>,
}

/// Account Holder response carrying the product-account sr25519 signature.
pub type StatementStoreProductSignResponse = Result<[u8; 64], String>;

/// Core-only request for a fixed-domain Media endpoint certificate.
/// The outer canonical product must exactly match the encoded advertisement;
/// the signer independently derives its Index(0) account.
#[derive(Clone, PartialEq, Eq, Encode, Decode, derive_more::Debug)]
#[debug("MediaEndpointCertificationRequest(<redacted>)")]
pub struct MediaEndpointCertificationRequest {
	pub product_id: String,
	pub unsigned_advertisement: Vec<u8>,
}

/// Finite diagnostics for the private certification channel.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode, derive_more::Display)]
#[must_use]
pub enum MediaEndpointCertificationError {
	#[display("Disconnected")]
	Disconnected,
	#[display("Rejected")]
	Rejected,
	#[display("Media certification unavailable")]
	Unavailable,
}

impl crate::host_internal::sso_wire::SsoError for MediaEndpointCertificationError {
	fn not_connected() -> Self {
		Self::Disconnected
	}
}

pub type MediaEndpointCertificationResponse = Result<[u8; 64], MediaEndpointCertificationError>;

/// Request sent when a product asks the signing host to create a transaction
/// for a product-derived account.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct CreateTransactionRequest {
	/// Transaction payload to build.
	pub payload: CreateTransactionPayload,
}

/// Versioned transaction-creation payload.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum CreateTransactionPayload {
	/// Version 1 product-account payload.
	V1(SsoProductTxPayload),
}

/// A product-account transaction as it crosses to the signing host.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct SsoProductTxPayload {
	/// Product account that signs.
	pub signer: ProductAccountId,
	/// Chain the transaction is for.
	pub genesis_hash: [u8; 32],
	/// SCALE-encoded call.
	pub call_data: Vec<u8>,
	/// Extensions the caller supplied.
	pub extensions: Vec<TxPayloadExtension>,
	/// Transaction extension version.
	pub tx_ext_version: u8,
}

impl SsoProductTxPayload {
	/// The relayed form of a product transaction.
	pub fn from_product_payload(payload: ProductAccountTxPayload) -> Self {
		Self {
			signer: payload.signer,
			genesis_hash: payload.genesis_hash,
			call_data: payload.call_data,
			extensions: payload.extensions,
			tx_ext_version: payload.tx_ext_version,
		}
	}

	/// The payload the signing host reviews and signs.
	pub fn into_product_payload(self) -> ProductAccountTxPayload {
		ProductAccountTxPayload {
			signer: self.signer,
			genesis_hash: self.genesis_hash,
			call_data: self.call_data,
			extensions: self.extensions,
			tx_ext_version: self.tx_ext_version,
		}
	}
}

/// Request sent when a product asks the signing host to create a transaction
/// for a user-imported legacy account.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct CreateTransactionWithLegacyAccountRequest {
	/// Transaction payload to build.
	pub payload: CreateTransactionLegacyPayload,
}

/// Host-owned Chat operations carried over encrypted SSO.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum SsoProductDeviceChatOperation {
	/// Retained for decoding only; high-level Chat execution is retired.
	#[codec(index = 6)]
	V2(truapi::v02::HostProductDeviceChatRequest),
	/// Narrow product-owned Chat boundary; tags 0 through 5 remain invalid.
	#[codec(index = 7)]
	V3(truapi::latest::HostProductDeviceChatRequest),
}

/// Public Chat views and typed failures returned by the signing authority.
pub type ProductDeviceChatResponse = Result<
	truapi::versioned::account::HostProductDeviceChatResponse,
	truapi::versioned::account::HostProductDeviceChatError,
>;

/// Incoming payment funding; source secrets stay inside the encrypted SSO channel.
///
/// The wrapper also guards requests while queued or cancelled before dispatch.
#[derive(Clone, PartialEq, Eq, Encode, Decode)]
pub struct PaymentTopUpRequest {
	/// Caller authenticated by the product connection or paired host.
	pub calling_product_id: ProductId,
	/// Existing versioned payment request, including caller-supplied funding keys.
	pub payload: truapi::versioned::payment::HostPaymentTopUpRequest,
}

impl PaymentTopUpRequest {
	pub(crate) fn into_parts(mut self) -> (ProductId, truapi::latest::HostPaymentTopUpRequest) {
		use truapi::versioned::IntoLatest;
		let payload = core::mem::replace(
			&mut self.payload,
			truapi::versioned::payment::HostPaymentTopUpRequest::V1(
				truapi::v01::HostPaymentTopUpRequest {
					id: [0; 32],
					into: None,
					amount: 0,
					source: truapi::v01::PaymentTopUpSource::Coins {
						sr25519_secret_keys: Vec::new(),
					},
				},
			),
		)
		.into_latest();
		(self.calling_product_id.clone(), payload)
	}
}

impl fmt::Debug for PaymentTopUpRequest {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("PaymentTopUpRequest")
			.field("calling_product_id", &self.calling_product_id)
			.field("payload", &"[REDACTED]")
			.finish()
	}
}

impl Drop for PaymentTopUpRequest {
	fn drop(&mut self) {
		use zeroize::Zeroize;
		let source = match &mut self.payload {
			truapi::versioned::payment::HostPaymentTopUpRequest::V1(payload) => &mut payload.source,
			truapi::versioned::payment::HostPaymentTopUpRequest::V2(payload) => &mut payload.source,
		};
		match source {
			truapi::v01::PaymentTopUpSource::PrivateKey { sr25519_secret_key } => {
				sr25519_secret_key.zeroize();
			},
			truapi::v01::PaymentTopUpSource::Coins { sr25519_secret_keys } => {
				sr25519_secret_keys.zeroize();
			},
			truapi::v01::PaymentTopUpSource::ProductAccount { .. } => {},
		}
	}
}

/// Payment failure with a secret-safe transcript representation.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct PaymentTopUpError(pub truapi::v01::HostPaymentTopUpError);

impl fmt::Display for PaymentTopUpError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(match &self.0 {
			truapi::v01::HostPaymentTopUpError::InsufficientFunds => "Insufficient funds",
			truapi::v01::HostPaymentTopUpError::InvalidSource => "Invalid payment source",
			truapi::v01::HostPaymentTopUpError::PartialPayment { .. } => "Partial payment",
			truapi::v01::HostPaymentTopUpError::Unknown { .. } => "Payment top-up unavailable",
			truapi::v01::HostPaymentTopUpError::SourceBusy => "Payment source busy",
			truapi::v01::HostPaymentTopUpError::InvalidAmount => "Invalid payment amount",
			truapi::v01::HostPaymentTopUpError::AlreadyExists => "Payment top-up already exists",
		})
	}
}

/// Success is returned only after the wallet has credited the incoming funding.
pub type PaymentTopUpResponse = Result<(), PaymentTopUpError>;

/// Versioned legacy transaction-creation payload.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum CreateTransactionLegacyPayload {
	/// Version 1 legacy-account payload.
	V1(LegacyAccountTxPayload),
}

/// SCALE-encoded transaction for a product or legacy account, or an error description.
/// Signed unless the request supplied its own V5 `VerifyMultiSignature` extension.
pub type CreateTransactionResponse = Result<Vec<u8>, String>;

/// Decoded inbound statement-channel outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SsoSessionStatement {
	/// The outbound request statement was acknowledged with a success code.
	RequestAccepted,
	/// The peer acknowledged the outbound request statement with this
	/// failure code, so no answer to it is coming.
	RequestRefused(SsoResponseCode),
	/// Application messages in wire order, each decoded on its own so a
	/// consumer can stop at its match before a later undecodable message.
	RemoteMessages(Vec<Result<v1::RemoteMessage, String>>),
}

/// Decode and classify an inbound encrypted SSO session statement.
pub fn decode_sso_session_statement(
	session: &SsoSessionInfo,
	statement: &[u8],
	expected_statement_request_id: &str,
) -> Result<Option<SsoSessionStatement>, String> {
	let verified =
		decode_verified_statement_data(statement, None).map_err(|err| err.to_string())?;
	// Freshness gate against replay: a statement whose expiry is in the past
	// is ignored. Trusts the local clock.
	if verified
		.expiry
		.is_some_and(|expiry| statement_expiry_elapsed(expiry, current_unix_secs()))
	{
		return Ok(None);
	}
	let encrypted = verified.data;
	let data = Zeroizing::new(decrypt_session_statement_data(session, &encrypted)?);
	if verified.signer == session.ss_public_key {
		return match &*data {
			SsoStatementData::Response { request_id, response_code }
				if request_id == expected_statement_request_id =>
			{
				classify_response_ack(request_id.clone(), *response_code).map(Some)
			},
			_ => Ok(None),
		};
	}
	if verified.signer != session.identity_account_id {
		return Err("statement proof signer does not match expected peer".to_string());
	}
	match &*data {
		SsoStatementData::Response { request_id, response_code }
			if request_id == expected_statement_request_id =>
		{
			classify_response_ack(request_id.clone(), *response_code).map(Some)
		},
		SsoStatementData::Response { .. } => Ok(None),
		SsoStatementData::Request { data, .. } => Ok(Some(SsoSessionStatement::RemoteMessages(
			data.iter()
				.map(|message| {
					decode_remote_message(message).map(|message| {
						let RemoteMessageData::V1(message) = message.data;
						message
					})
				})
				.collect(),
		))),
	}
}

fn classify_response_ack(
	request_id: String,
	response_code: u8,
) -> Result<SsoSessionStatement, String> {
	match SsoResponseCode::try_from(response_code) {
		Ok(SsoResponseCode::Success) => Ok(SsoSessionStatement::RequestAccepted),
		Ok(code) => Ok(SsoSessionStatement::RequestRefused(code)),
		Err(()) => Err(format!("SSO request {request_id} was rejected: unknown")),
	}
}

/// Inbound request decoded from a peer-signed session statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingSsoRequest {
	/// Statement-level request id used by the transport acknowledgement.
	pub request_id: String,
	/// Statement expiry as unix seconds, when supplied by the peer.
	pub expires_at_unix_secs: Option<u64>,
	/// Application messages batched into the request.
	pub messages: Vec<RemoteMessage>,
}

/// Failure decoding a peer request statement.
///
/// `request_id` is present when the encrypted envelope decoded far enough for
/// the responder to acknowledge the statement with
/// [`SsoResponseCode::DecodingFailed`].
#[derive(Debug, Clone, derive_more::Display)]
#[display("{reason}")]
pub struct SsoRequestDecodeError {
	/// Statement-level request id, when recoverable.
	pub request_id: Option<String>,
	/// Human-readable failure description.
	pub reason: String,
}

impl SsoRequestDecodeError {
	fn unrecoverable(reason: String) -> Self {
		Self { request_id: None, reason }
	}
}

/// Decode a peer request for a signing-host responder.
///
/// Own echoes, response acknowledgements, and expired statements are ignored.
pub fn decode_incoming_sso_request(
	session: &SsoSessionInfo,
	statement: &[u8],
) -> Result<Option<IncomingSsoRequest>, SsoRequestDecodeError> {
	let verified = decode_verified_statement_data(statement, None)
		.map_err(|err| SsoRequestDecodeError::unrecoverable(err.to_string()))?;
	if verified.signer == session.ss_public_key {
		return Ok(None);
	}
	if verified.signer != session.identity_account_id {
		return Err(SsoRequestDecodeError::unrecoverable(
			"statement proof signer does not match expected peer".to_string(),
		));
	}
	if verified
		.expiry
		.is_some_and(|expiry| statement_expiry_elapsed(expiry, current_unix_secs()))
	{
		return Ok(None);
	}
	let data = Zeroizing::new(
		decrypt_session_statement_data(session, &verified.data)
			.map_err(SsoRequestDecodeError::unrecoverable)?,
	);
	match &*data {
		SsoStatementData::Response { .. } => Ok(None),
		SsoStatementData::Request { request_id, data } => {
			let messages = data
				.iter()
				.map(|message| decode_remote_message(message))
				.collect::<Result<Vec<_>, _>>()
				.map_err(|reason| SsoRequestDecodeError {
					request_id: Some(request_id.clone()),
					reason,
				})?;
			Ok(Some(IncomingSsoRequest {
				request_id: request_id.clone(),
				expires_at_unix_secs: verified.expiry.map(|expiry| expiry >> 32),
				messages,
			}))
		},
	}
}

pub fn decode_remote_message(message: &[u8]) -> Result<RemoteMessage, String> {
	let mut input = message;
	let decoded = RemoteMessage::decode(&mut input)
		.map_err(|error| format!("invalid SSO remote message: {error}"))?;
	if !input.is_empty() {
		return Err("invalid SSO remote message: trailing bytes".to_string());
	}
	Ok(decoded)
}

/// Build the signed transport acknowledgement for a peer-initiated request.
pub fn build_signed_session_response_statement(
	session: &SsoSessionInfo,
	request_id: String,
	response_code: u8,
	expiry: u64,
) -> Result<Vec<u8>, String> {
	let encrypted = encrypt_session_statement_data(
		session,
		&SsoStatementData::Response { request_id, response_code },
	)?;
	build_signed_statement(
		session,
		peer_response_channel(session),
		session.session_id_peer,
		encrypted,
		expiry,
	)
}

/// Build a signed outbound SSO request statement with a random nonce.
pub fn build_outgoing_request_statement(
	session: &SsoSessionInfo,
	statement_request_id: String,
	messages: Vec<RemoteMessage>,
	expiry: u64,
) -> Result<Vec<u8>, String> {
	let encrypted = encrypt_outgoing_request_data(session, statement_request_id, messages)?;
	build_signed_session_request_statement(session, encrypted, expiry)
}

/// Build a signed outbound SSO request statement with a caller-supplied nonce.
#[cfg(test)]
pub fn build_outgoing_request_statement_with_nonce(
	session: &SsoSessionInfo,
	statement_request_id: String,
	messages: Vec<RemoteMessage>,
	expiry: u64,
	nonce: [u8; AEAD_NONCE_LEN],
) -> Result<Vec<u8>, String> {
	let encrypted =
		encrypt_outgoing_request_data_with_nonce(session, statement_request_id, messages, nonce)?;
	build_signed_session_request_statement(session, encrypted, expiry)
}

fn encrypt_outgoing_request_data(
	session: &SsoSessionInfo,
	statement_request_id: String,
	messages: Vec<RemoteMessage>,
) -> Result<Vec<u8>, String> {
	encrypt_session_statement_data(
		session,
		&Zeroizing::new(outgoing_request_data(statement_request_id, messages)),
	)
}

#[cfg(test)]
fn encrypt_outgoing_request_data_with_nonce(
	session: &SsoSessionInfo,
	statement_request_id: String,
	messages: Vec<RemoteMessage>,
	nonce: [u8; AEAD_NONCE_LEN],
) -> Result<Vec<u8>, String> {
	encrypt_session_statement_data_with_nonce(
		session,
		&Zeroizing::new(outgoing_request_data(statement_request_id, messages)),
		nonce,
	)
}

fn outgoing_request_data(
	statement_request_id: String,
	messages: Vec<RemoteMessage>,
) -> SsoStatementData {
	SsoStatementData::Request {
		request_id: statement_request_id,
		data: messages.into_iter().map(|message| message.encode()).collect(),
	}
}

#[cfg(test)]
mod tests;
