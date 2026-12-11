//! V1 application messages exchanged on the encrypted SSO channel.
//!
//! Baseline variants are specified in host-spec B.5:
//! <https://github.com/paritytech/host-spec/blob/adb3989208ae1c2107dbf0159611353e6989422c/spec/B-inter-host.md?plain=1#L189-L208>
//! Additional deployed variants are tracked as divergence D-B.5.6:
//! <https://github.com/paritytech/host-spec/blob/adb3989208ae1c2107dbf0159611353e6989422c/divergences.md?plain=1#L26-L35>
//! The session key change, variants 25 and 26, is a truapi extension that
//! host-spec does not describe yet.

use parity_scale_codec::{Decode, Encode};
use truapi::latest::{
	HostAccountCreateProofRequest, HostAccountGetAliasRequest, HostAccountListRingVrfKeysRequest,
	HostAccountRegisterRingVrfKeyRequest, HostAccountRingVrfSignRequest, HostAccountSignVrfRequest,
};

use super::{
	AutoRenewChange, CreateAccountProofResponse, CreateTransactionRequest,
	CreateTransactionResponse, CreateTransactionWithLegacyAccountRequest, GetAccountAliasResponse,
	HonourOperation, HonourResponse, HonourStatusQuery, HonourStatusResponse,
	ListRingVrfKeysResponse, ProductRequest, ProductSubtreeRequest, ProductSubtreeResponse,
	RegisterRingVrfKeyResponse, RenewalListResponse, ResourceAllocationRequest,
	ResourceAllocationResponse, Response, RingVrfSignResponse, RotateSessionRequest,
	RotateSessionResponse, SetAutoRenewResponse, SignRawWithLegacyAccountRequest,
	SignRawWithLegacyAccountResponse, SignRequest, SignResponse, SignVrfResponse, Withdrawal,
};

/// v1 messages exchanged with the paired signing host over the encrypted SSO channel.
///
/// The variant order is part of the SCALE wire protocol used inside
/// statement-store session statements.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum RemoteMessage {
	/// The peer is ending the SSO session.
	Disconnected,
	/// Ask the signing host to sign a payload or raw data with a product account.
	SignRequest(SignRequest),
	/// Signing host's answer to [`RemoteMessage::SignRequest`].
	SignResponse(Response<SignResponse>),
	/// Ask the Account Holder for a contextual alias.
	GetAccountAliasRequest(ProductRequest<HostAccountGetAliasRequest>),
	/// Account Holder's answer to [`RemoteMessage::GetAccountAliasRequest`].
	GetAccountAliasResponse(Response<GetAccountAliasResponse>),
	/// Ask the signing host to allocate SSO-backed resources.
	ResourceAllocationRequest(ResourceAllocationRequest),
	/// Signing host's answer to [`RemoteMessage::ResourceAllocationRequest`].
	ResourceAllocationResponse(Response<ResourceAllocationResponse>),
	/// Ask the signing host to create a signed product-account transaction.
	CreateTransactionRequest(CreateTransactionRequest),
	/// Signing host's answer to either transaction-creation request.
	CreateTransactionResponse(Response<CreateTransactionResponse>),
	/// Ask the signing host to create a signed legacy-account transaction.
	CreateTransactionWithLegacyAccountRequest(CreateTransactionWithLegacyAccountRequest),
	/// Ask the signing host to sign raw data with a legacy account.
	SignRawWithLegacyAccountRequest(SignRawWithLegacyAccountRequest),
	/// Signing host's answer to [`RemoteMessage::SignRawWithLegacyAccountRequest`].
	SignRawWithLegacyAccountResponse(Response<SignRawWithLegacyAccountResponse>),
	/// Ask the Account Holder for a ring-VRF proof.
	CreateAccountProofRequest(ProductRequest<HostAccountCreateProofRequest>),
	/// Account Holder's answer to [`RemoteMessage::CreateAccountProofRequest`].
	CreateAccountProofResponse(Response<CreateAccountProofResponse>),
	/// Ask the Account Holder to sign an RFC-0023 sr25519 VRF transcript.
	#[codec(index = 14)]
	SignVrfRequest(ProductRequest<HostAccountSignVrfRequest>),
	/// Account Holder's answer to [`RemoteMessage::SignVrfRequest`].
	#[codec(index = 15)]
	SignVrfResponse(Response<SignVrfResponse>),
	/// Consent-free request for a product's hard-subtree public key.
	#[codec(index = 16)]
	ProductSubtreeRequest(ProductSubtreeRequest),
	/// Account Holder's answer to [`RemoteMessage::ProductSubtreeRequest`].
	#[codec(index = 17)]
	ProductSubtreeResponse(Response<ProductSubtreeResponse>),
	/// Register a ring-VRF key with the Account Holder.
	#[codec(index = 18)]
	RegisterRingVrfKeyRequest(ProductRequest<HostAccountRegisterRingVrfKeyRequest>),
	/// Account Holder's answer to [`RemoteMessage::RegisterRingVrfKeyRequest`].
	#[codec(index = 19)]
	RegisterRingVrfKeyResponse(Response<RegisterRingVrfKeyResponse>),
	/// List registered ring-VRF keys.
	#[codec(index = 20)]
	ListRingVrfKeysRequest(ProductRequest<HostAccountListRingVrfKeysRequest>),
	/// Account Holder's answer to [`RemoteMessage::ListRingVrfKeysRequest`].
	#[codec(index = 21)]
	ListRingVrfKeysResponse(Response<ListRingVrfKeysResponse>),
	/// Sign bytes with a registered ring-VRF key.
	#[codec(index = 22)]
	RingVrfSignRequest(ProductRequest<HostAccountRingVrfSignRequest>),
	/// Account Holder's answer to [`RemoteMessage::RingVrfSignRequest`].
	#[codec(index = 23)]
	RingVrfSignResponse(Response<RingVrfSignResponse>),
	/// The pairing host withdraws a request it published; meaningful only from
	/// the pairing host.
	#[codec(index = 24)]
	Cancel(Withdrawal),
	/// The pairing host replaces its session keys; meaningful only from the
	/// pairing host.
	#[codec(index = 25)]
	RotateSessionRequest(RotateSessionRequest),
	/// Signing host's answer to [`RemoteMessage::RotateSessionRequest`].
	#[codec(index = 26)]
	RotateSessionResponse(Response<RotateSessionResponse>),
	/// Cast or clear the user's Honour vote with the personhood key.
	#[codec(index = 27)]
	HonourRequest(ProductRequest<HonourOperation>),
	/// Account Holder's answer to [`RemoteMessage::HonourRequest`].
	#[codec(index = 28)]
	HonourResponse(Response<HonourResponse>),
	/// Requests the status of an Honour vote or clear.
	#[codec(index = 29)]
	HonourStatusRequest(ProductRequest<HonourStatusQuery>),
	/// Account Holder's answer to [`RemoteMessage::HonourStatusRequest`].
	#[codec(index = 30)]
	HonourStatusResponse(Response<HonourStatusResponse>),
	/// Turn auto-renew on or off for data a product stored on Bulletin.
	#[codec(index = 31)]
	SetAutoRenewRequest(ProductRequest<AutoRenewChange>),
	/// Account Holder's answer to [`RemoteMessage::SetAutoRenewRequest`].
	#[codec(index = 32)]
	SetAutoRenewResponse(Response<SetAutoRenewResponse>),
	/// Ask the Account Holder for a product's renewal list.
	#[codec(index = 33)]
	RenewalListRequest(ProductRequest<()>),
	/// Account Holder's answer to [`RemoteMessage::RenewalListRequest`].
	#[codec(index = 34)]
	RenewalListResponse(Response<RenewalListResponse>),
}
