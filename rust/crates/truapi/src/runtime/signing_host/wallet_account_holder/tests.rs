use super::*;
use crate::{
	Spawner,
	platform::{HostInfo, ProductContext},
	runtime::{
		authority::{AccountCaller, AccountInvocation},
		membership::{MembershipProver, RingVrfSigner},
		statement_allowance::signer_with_entropy,
	},
	test_support::{StubPlatform, ring_location_fixture, test_stack},
};
use truapi::{
	CallContext,
	latest::{DerivationIndex, HostAccountRingVrfSignRequest},
};

/// An unlocked wallet over `platform`, activated from `entropy` repeated.
pub fn unlocked_wallet(
	platform: StubPlatform,
	network_suffix: &str,
	entropy: u8,
) -> Arc<WalletAccountHolder> {
	let services = RuntimeServices::new(
		Arc::new(platform),
		HostInfo {
			name: "wallet test".to_string(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Unknown,
		},
		test_stack(network_suffix, [0; 32], [0; 32], [0xcc; 32]),
		Spawner::for_test(),
	);
	let registry = RingVrfRegistryStore::new(services.platform.clone(), services.stack());
	let consent =
		Arc::new(ProductConsent::new(services.platform.clone(), services.stack().clone()));
	let membership = MembershipProver::over_chain(&services.chain);
	let wallet = WalletAccountHolder::new(services, consent, membership, registry);
	wallet.install(wallet.prepare_activation(RootEntropy::new([entropy; 32]), None).unwrap());
	wallet
}

fn wallet(network_suffix: &str) -> Arc<WalletAccountHolder> {
	unlocked_wallet(StubPlatform::default(), network_suffix, 7)
}

/// Wallet-internal allowance proofs use the reserved `peopl.<suffix>` keys the
/// mobile hosts derive on the same network, full person first so a full person
/// spends its wider slot budget first, and the session's identity is the
/// network's `peopl.<suffix>` account 0.
#[test]
fn reserved_identities_follow_the_network_and_collection_order() {
	for suffix in ["dot", "paseo"] {
		let wallet = wallet(suffix);
		let session = wallet.current_session().unwrap();
		let personhood = futures::executor::block_on(wallet.personhood_prover(&session)).unwrap();
		let member_key = |collection| personhood.signer(collection).unwrap().member_key().unwrap();
		let members = PersonhoodCollection::ALL.map(|collection| (collection, member_key(collection)));
		let root_entropy = RootEntropy::new([7; 32]);
		let expected = [(PersonhoodCollection::People, 0), (PersonhoodCollection::LitePeople, 1)]
			.map(|(collection, index)| {
				let entropy = root_entropy
					.derive_ring_vrf_entropy(
						&ProductId::for_test(&format!("peopl.{suffix}")),
						&DerivationIndex::Index(index),
					)
					.unwrap();
				(collection, signer_with_entropy(entropy).member_key().unwrap())
			});
		assert_eq!(members, expected);
		let identity = root_entropy.derive_identity_keypair(suffix).unwrap();
		assert_eq!(session.identity_account_id, Some(identity.public.to_bytes()));
	}
}

/// A registry entry whose key this wallet does not derive is refused, so the
/// wallet never signs under a public key it does not hold.
#[test]
fn direct_signing_rejects_registry_public_key_mismatched_with_wallet() {
	let wallet = wallet("dot");
	let session = wallet.current_session().unwrap();
	let product = ProductContext::new(ProductId::for_test("myapp.dot"));
	let handle = ProductAccountId {
		dot_ns_identifier: product.product_id.clone(),
		derivation_index: DerivationIndex::Index(8),
	};
	futures::executor::block_on(wallet.ring_vrf_registry.register(
		session.public_key,
		handle.clone(),
		ring_location_fixture(),
		[0xFF; 32],
	))
	.expect("synthetic registry entry persists");

	let request = wallet
		.serve(HostAccountRingVrfSignRequest {
			key_handle: handle,
			message: b"reject mismatched registry state".to_vec(),
		})
		.unwrap();
	let error = futures::executor::block_on(wallet.ring_vrf_sign(
		AccountInvocation {
			call: &CallContext::default(),
			session: &session,
			caller: AccountCaller::Local { product: &product },
		},
		request,
	))
	.unwrap_err();

	std::assert_matches!(
		error,
		RingVrfError::Unknown { reason } if reason.contains("does not match the active wallet")
	);
}

/// Every derivation keyed by a product id refuses an id the stack serves no
/// product under, whoever asked for it. A paired host's request reaches these
/// without a handler's check. On a stack with another TLD that includes a
/// `dot` id: its keys are a Polkadot product's, and the stack serves that name
/// under its own TLD.
#[test]
fn no_key_is_derived_for_an_id_the_stack_does_not_serve() {
	let derives_on = |stack: Stack, product: &str| {
		let keys = WalletKeys::new(RootEntropy::new([7; 32]), stack);
		let product_id = ProductId::for_test(product);
		let account = ProductAccountId {
			dot_ns_identifier: product_id.clone(),
			derivation_index: DerivationIndex::Index(0),
		};
		[
			keys.product_subtree_keypair(&product_id).is_ok(),
			keys.product_keypair(&account).is_ok(),
			keys.ring_vrf_entropy(&account).is_ok(),
			keys.ring_vrf_domain_entropy(&product_id).is_ok(),
			keys.derive_entropy(&product_id, b"context").is_ok(),
			keys.statement_allowance_key(&product_id).is_ok(),
			keys.bulletin_allowance_key(&product_id).is_ok(),
		]
	};

	let derives = |product| derives_on(crate::test_support::paseo_test_stack(), product);

	assert_eq!(derives("myapp.paseo"), [true; 7]);
	assert_eq!(derives("myapp.dot"), [false; 7]);
	assert_eq!(derives("myapp.testnet"), [false; 7]);
	assert_eq!(derives("example.com"), [false; 7]);
	assert_eq!(derives_on(crate::test_support::dot_test_stack(), "myapp.dot"), [true; 7]);
}
