//! What a wallet signs for calls, for its own products and for paired hosts.

use super::*;
use crate::{
	host_internal::sso_messages::{
		MediaEndpointCertificationError, MediaEndpointCertificationRequest, RemoteMessage,
		RemoteMessageData, v1,
	},
	host_logic::{
		media_protocol::{
			MAX_PACKET_BYTES, MAX_PRODUCT_ID_BYTES, MAX_UNSIGNED_ADVERTISEMENT_BYTES,
			MediaIdentity, RuntimeSecrets, UnsignedAdvertisement,
		},
		statement_store::decode_verified_statement_data,
	},
	runtime::{host_accounts::MediaAccounts, sso_service::Dispatch},
	unix_time::current_unix_secs,
};
use parity_scale_codec::Encode;

/// An active wallet with its session, and the advertisement of an endpoint of
/// `myapp.dot` it is meant to sign.
fn wallet_with_endpoint() -> (Arc<SigningHost>, AuthoritySession, UnsignedAdvertisement) {
	let (services, authority) = signing_runtime();
	futures::executor::block_on(authority.activate_local_session(RootEntropy::new(ENTROPY)))
		.unwrap();
	let session = authority.accounts().current_session().unwrap();
	let keys = RuntimeSecrets::generate(
		MediaIdentity {
			network: services.stack().chains().people,
			product_id: "myapp.dot".to_string(),
			account: product_account(0),
		},
		8,
	)
	.unwrap();
	let now = current_unix_secs();
	(authority, session, keys.unsigned_advertisement(now, now + 60).unwrap())
}

fn product_account(index: u32) -> [u8; 32] {
	RootEntropy::new(ENTROPY)
		.derive_product_keypair(&ProductId::for_test("myapp.dot"), index_bytes(index))
		.unwrap()
		.public
		.to_bytes()
}

fn certify(
	authority: &SigningHost,
	session: &AuthoritySession,
	advertisement: UnsignedAdvertisement,
) -> Result<[u8; 64], AuthorityError> {
	futures::executor::block_on(authority.accounts().certify_endpoint(
		&CallContext::default(),
		session,
		&ProductContext::new(ProductId::for_test("myapp.dot")),
		advertisement,
	))
}

#[test]
fn an_endpoint_is_certified_only_for_the_products_first_account_on_this_network() {
	let (authority, session, unsigned) = wallet_with_endpoint();

	let signature = certify(&authority, &session, unsigned.clone()).unwrap();

	assert!(unsigned.clone().authenticate(signature, unsigned.issued_at).is_ok());
	let mut network = unsigned.network;
	network[0] ^= 1;
	let refused = [
		UnsignedAdvertisement { account: product_account(1), ..unsigned.clone() },
		UnsignedAdvertisement { network, ..unsigned.clone() },
		UnsignedAdvertisement { product_id: "other.dot".to_string(), ..unsigned },
	]
	.map(|advertisement| certify(&authority, &session, advertisement));
	assert_eq!(refused, [const { Err(AuthorityError::Rejected) }; 3]);
}

/// A product could otherwise certify an endpoint of its own making through
/// `sign_raw`, which signs whatever bytes it hands over.
#[test]
fn a_raw_signature_does_not_certify_an_endpoint() {
	let (authority, _, unsigned) = wallet_with_endpoint();
	let runtime = product_runtime(authority.services.clone(), authority);

	let HostSignRawResponse::V1(raw) = futures::executor::block_on(runtime.sign_raw(
		&CallContext::default(),
		HostSignRawRequest::V1(v01::HostSignRawRequest {
			account: v01::ProductAccountId {
				dot_ns_identifier: ProductId::for_test("myapp.dot"),
				derivation_index: v01::DerivationIndex::Index(0),
			},
			payload: v01::RawPayload::Bytes { bytes: unsigned.account_signing_input() },
		}),
	))
	.unwrap();

	let now = unsigned.issued_at;
	assert!(unsigned.authenticate(raw.signature.try_into().unwrap(), now).is_err());
}

#[test]
fn a_paired_host_gets_only_the_exact_advertisement_of_the_product_it_names_certified() {
	let (authority, _, unsigned) = wallet_with_endpoint();
	let payload = unsigned.encode();
	let mut trailing = payload.clone();
	trailing.push(0);
	let service = sso_service(&authority);
	let answer = |product_id: &str, unsigned_advertisement: Vec<u8>| {
		let request = RemoteMessage::request(
			"media-certificate".to_string(),
			MediaEndpointCertificationRequest {
				product_id: product_id.to_string(),
				unsigned_advertisement,
			},
		);
		let Ok(Dispatch::Response(answer)) = futures::executor::block_on(service.answer(request))
		else {
			panic!("expected a certification response");
		};
		let RemoteMessageData::V1(v1::RemoteMessage::MediaEndpointCertificationResponse(response)) =
			answer.message.data
		else {
			panic!("expected a certification response");
		};
		response.payload
	};

	let signature = answer("myapp.dot", payload.clone()).unwrap();

	let now = unsigned.issued_at;
	assert!(unsigned.authenticate(signature, now).is_ok());
	let long_product_id = "a".repeat(MAX_PRODUCT_ID_BYTES + 1);
	for (product_id, bytes) in [
		("other.dot", payload.clone()),
		("myapp.testnet", payload.clone()),
		("myapp.dot", trailing),
		("myapp.dot", vec![1; MAX_UNSIGNED_ADVERTISEMENT_BYTES + 1]),
		(long_product_id.as_str(), payload),
	] {
		assert_eq!(
			answer(product_id, bytes),
			Err(MediaEndpointCertificationError::Rejected),
			"{product_id}"
		);
	}
}

#[test]
fn a_packet_is_signed_with_the_identity_key_within_its_limits() {
	let (authority, session, unsigned) = wallet_with_endpoint();
	let expires_at = unsigned.expires_at;
	let accounts = authority.accounts();

	let statement = accounts
		.sign_statement(&session, vec![1, 2, 3], vec![[7; 32]], expires_at)
		.unwrap();

	let identity = RootEntropy::new(ENTROPY).derive_identity_keypair(TEST_NETWORK_SUFFIX).unwrap();
	let verified =
		decode_verified_statement_data(&statement, Some(identity.public.to_bytes())).unwrap();
	assert_eq!((verified.data, verified.expiry), (vec![1, 2, 3], Some(expires_at << 32)));
	let refused = [
		accounts.sign_statement(&session, vec![0; MAX_PACKET_BYTES + 1], vec![[7; 32]], expires_at),
		accounts.sign_statement(&session, vec![1], vec![[7; 32]; 5], expires_at),
		accounts.sign_statement(&session, vec![1], vec![[7; 32]], u64::MAX),
	];
	assert_eq!(refused, [const { Err(AuthorityError::Rejected) }; 3]);
}

#[test]
fn a_session_signs_nothing_after_logout_even_once_the_same_wallet_is_back() {
	let (authority, session, unsigned) = wallet_with_endpoint();
	let sign = || {
		authority
			.accounts()
			.sign_statement(&session, vec![1], vec![[7; 32]], unsigned.expires_at)
	};

	futures::executor::block_on(authority.disconnect());
	let signed_out = sign();
	futures::executor::block_on(authority.activate_local_session(RootEntropy::new(ENTROPY)))
		.unwrap();

	assert_eq!(
		(signed_out, sign(), certify(&authority, &session, unsigned.clone())),
		(
			Err(AuthorityError::Disconnected),
			Err(AuthorityError::Disconnected),
			Err(AuthorityError::Disconnected),
		)
	);
}

/// The wallet signs its own packets, so a granted request sets nothing up.
#[test]
fn a_wallet_grants_its_own_product_calling_without_starting_calls() {
	use crate::{
		api::permissions::Permissions,
		platform::PermissionAuthorizationStatus,
		versioned::permissions::{RemotePermissionRequest, RemotePermissionResponse},
	};
	let (authority, _, _) = wallet_with_endpoint();
	let runtime = product_runtime(authority.services.clone(), authority);
	futures::executor::block_on(async {
		let request =
			runtime.connection().calling_permission_authorization_request().await.unwrap();
		runtime
			.connection()
			.set_permission_authorization_status(request, PermissionAuthorizationStatus::Authorized)
			.await
			.unwrap();

		let RemotePermissionResponse::V1(response) = runtime
			.request_remote_permission(
				&CallContext::default(),
				RemotePermissionRequest::V1(v01::RemotePermissionRequest {
					permission: v01::RemotePermission::Calling,
				}),
			)
			.await
			.unwrap();

		assert!(response.granted);
	});
}
