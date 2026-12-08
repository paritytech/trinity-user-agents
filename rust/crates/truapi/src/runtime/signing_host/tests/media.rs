use super::*;
use crate::{
	Spawner,
	host_internal::sso_messages::{
		MediaEndpointCertificationError, MediaEndpointCertificationRequest,
		MediaEndpointCertificationResponse, v1,
	},
	host_logic::{
		media_protocol::{MAX_PACKET_BYTES, MediaIdentity, RuntimeSecrets, UnsignedAdvertisement},
		statement_store::decode_verified_statement_data,
	},
	runtime::media_identity::{MediaAuthority, resolve_identity},
	test_support::{UNSERVED_GENESIS, runtime_config, test_stack},
	unix_time::current_unix_secs,
};
use futures::executor::block_on;
use parity_scale_codec::Encode;

const PRODUCT: &str = "myapp.dot";
const NETWORK: [u8; 32] = [0xaa; 32];

fn active_wallet(platform: StubPlatform) -> (Arc<RuntimeServices>, Arc<SigningHost>) {
	let (config, _) = runtime_config(PRODUCT);
	let services = RuntimeServices::new(
		Arc::new(platform),
		config.host.host_info,
		test_stack("dot", NETWORK, [0xbb; 32], UNSERVED_GENESIS),
		Spawner::for_test(),
	);
	let wallet = SigningHost::new(services.clone());
	block_on(wallet.activate_local_session(RootEntropy::new(ENTROPY))).unwrap();
	(services, wallet)
}

fn product_key(index: u32) -> [u8; 32] {
	RootEntropy::new(ENTROPY)
		.derive_product_keypair(&ProductId::for_test(PRODUCT), index_bytes(index))
		.unwrap()
		.public
		.to_bytes()
}

fn advertisement() -> UnsignedAdvertisement {
	let identity =
		MediaIdentity { network: NETWORK, product_id: PRODUCT.into(), account: product_key(0) };
	let keys = RuntimeSecrets::generate(identity, 8).unwrap();
	let now = current_unix_secs();
	keys.unsigned_advertisement(now, now + 60).unwrap()
}

#[test]
fn media_identity_and_certificate_use_index_zero_not_public_raw_signing() {
	let (services, wallet) = active_wallet(StubPlatform {
		sign_raw_confirmed: true,
		..Default::default()
	});
	let authority: &dyn MediaAuthority = wallet.accounts().as_ref();
	let cx = CallContext::default();
	let product = ProductContext::new(ProductId::for_test(PRODUCT));
	let (session, identity) = block_on(resolve_identity(&services, authority, &product, &cx)).unwrap();
	assert_eq!(
		(identity.network, identity.product_id.as_str(), identity.account),
		(NETWORK, PRODUCT, product_key(0)),
	);

	let unsigned = advertisement();
	let signature =
		block_on(authority.certify_media_endpoint(&cx, &session, unsigned.clone())).unwrap();
	unsigned.clone().authenticate(signature, unsigned.issued_at).unwrap();
	let wrong_account = UnsignedAdvertisement { account: product_key(1), ..unsigned.clone() };
	let wrong_network = UnsignedAdvertisement { network: [0xbb; 32], ..unsigned.clone() };
	let wrong_product = UnsignedAdvertisement { product_id: "other.dot".into(), ..unsigned.clone() };
	for wrong in [wrong_account, wrong_network, wrong_product] {
		assert_eq!(
			block_on(authority.certify_media_endpoint(&cx, &session, wrong)),
			Err(AuthorityError::Rejected),
		);
	}

	let runtime = product_runtime(services, wallet);
	let request = HostSignRawRequest::V1(v01::HostSignRawRequest {
		account: v01::ProductAccountId {
			dot_ns_identifier: product.product_id,
			derivation_index: v01::DerivationIndex::Index(0),
		},
		payload: v01::RawPayload::Bytes { bytes: unsigned.account_signing_input() },
	});
	let HostSignRawResponse::V1(raw) = block_on(runtime.sign_raw(&cx, request)).unwrap();
	let now = unsigned.issued_at;
	assert!(unsigned.authenticate(raw.signature.try_into().unwrap(), now).is_err());
}

#[test]
fn local_wallet_grants_calling_without_opening_media_or_requesting_product_allowance() {
	use crate::platform::PermissionAuthorizationStatus;
	use truapi::{api::Permissions, versioned::permissions::{RemotePermissionRequest, RemotePermissionResponse}};

	let (services, wallet) = active_wallet(StubPlatform::default());
	let runtime = product_runtime(services, wallet);
	block_on(async {
		let scoped = runtime.calling_permission_authorization_request().await.unwrap();
		runtime.connection.set_permission_authorization_status(scoped, PermissionAuthorizationStatus::Authorized).await.unwrap();
		let RemotePermissionResponse::V1(response) = runtime.request_remote_permission(
			&CallContext::default(),
			RemotePermissionRequest::V1(v01::RemotePermissionRequest { permission: v01::RemotePermission::Calling }),
		).await.unwrap();
		assert!(response.granted);
	});
}

#[test]
fn media_sso_certificate_binds_the_outer_product_and_the_entire_payload() {
	let (_, wallet) = active_wallet(StubPlatform::default());
	let service = sso_service(&wallet);
	let unsigned = advertisement();
	let payload = unsigned.encode();
	let request = |id: &str, product_id: &str, payload: Vec<u8>| -> MediaEndpointCertificationResponse {
		let request = RemoteMessage::request(
			id.into(),
			MediaEndpointCertificationRequest {
				product_id: product_id.into(),
				unsigned_advertisement: payload,
			},
		);
		let Dispatch::Response(answer) = block_on(service.answer(request)).unwrap() else {
			panic!("expected a certificate reply");
		};
		let RemoteMessageData::V1(v1::RemoteMessage::MediaEndpointCertificationResponse(response)) =
			answer.message.data
		else {
			panic!("expected the private Media response");
		};
		response.payload
	};
	let signature = request("correct", PRODUCT, payload.clone()).unwrap();
	unsigned.clone().authenticate(signature, unsigned.issued_at).unwrap();
	assert_eq!(
		request("different", "other.dot", payload.clone()),
		Err(MediaEndpointCertificationError::Rejected),
	);
	assert_eq!(
		request("noncanonical", "MYAPP.DOT", payload.clone()),
		Err(MediaEndpointCertificationError::Rejected),
	);
	let mut trailing = payload;
	trailing.push(0);
	assert_eq!(
		request("trailing", PRODUCT, trailing),
		Err(MediaEndpointCertificationError::Rejected),
	);
	block_on(wallet.disconnect());
	assert_eq!(
		request("locked", PRODUCT, unsigned.encode()),
		Err(MediaEndpointCertificationError::Disconnected),
	);
}

#[test]
fn media_transport_reuses_the_wallet_identity_and_fences_lock_and_reactivation() {
	let (_, wallet) = active_wallet(StubPlatform::default());
	let authority: &dyn MediaAuthority = wallet.accounts().as_ref();
	let session = authority.current_session().unwrap();
	let unsigned = advertisement();
	let expiry = unsigned.expires_at;
	let identity = RootEntropy::new(ENTROPY).derive_identity_keypair(TEST_NETWORK_SUFFIX).unwrap();
	let statement = authority
		.sign_media_statement(&session, vec![1, 2, 3], vec![[7; 32]], expiry)
		.unwrap();
	let verified =
		decode_verified_statement_data(&statement, Some(identity.public.to_bytes())).unwrap();
	assert_eq!(verified.data, vec![1, 2, 3]);
	assert_eq!(verified.expiry, Some(expiry << 32));
	for (payload, topics, expires_at) in [
		(vec![0; MAX_PACKET_BYTES + 1], vec![[7; 32]], expiry),
		(vec![1], vec![[7; 32]; 5], expiry),
		(vec![1], vec![[7; 32]], u64::MAX),
	] {
		assert_eq!(
			authority.sign_media_statement(&session, payload, topics, expires_at),
			Err(AuthorityError::Rejected),
		);
	}
	block_on(wallet.disconnect());
	assert_eq!(
		authority.sign_media_statement(&session, vec![1], vec![[7; 32]], expiry),
		Err(AuthorityError::Disconnected),
	);
	block_on(wallet.activate_local_session(RootEntropy::new(ENTROPY))).unwrap();
	assert_eq!(
		block_on(authority.certify_media_endpoint(&CallContext::default(), &session, unsigned)),
		Err(AuthorityError::Disconnected),
	);
	assert_eq!(
		authority.sign_media_statement(&session, vec![1], vec![[7; 32]], expiry),
		Err(AuthorityError::Disconnected),
	);
}
