use super::*;
use crate::dotns_views::{TLD_WITHOUT_VIEW, network_tld};
use alloy_sol_types::SolCall;

/// The account whose usernames the classification tests resolve.
const ACCOUNT: [u8; 32] = [0x11; 32];

// Golden vectors from the validated reference implementation in
// pop-dotns-testing: reservation.ts, proof.ts, verify.ts.
const RESERVATION_WITH_RESERVED: &str = "64706f703a646f746e732d676174657761793a72657365727665111111111111111111111111111111111111111111111111111111111111111122222222222222222222222222222222222222222222222222222222222222221c616c696365626305013333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333013072657365727665646e616d65035e486800000000";
const RESERVATION_NO_RESERVED: &str = "64706f703a646f746e732d676174657761793a72657365727665111111111111111111111111111111111111111111111111111111111111111122222222222222222222222222222222222222222222222222222222222222221c616c69636562630501333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333333300035e486800000000";

#[test]
fn reservation_message_matches_reference_vectors() {
	let with_reserved = build_reservation_message(
		&[0x11; 32],
		&[0x22; 32],
		b"alicebc",
		&[0x33; 65],
		Some(b"reservedname"),
		1749573123,
	);
	assert_eq!(hex::encode(&with_reserved), RESERVATION_WITH_RESERVED);

	let without = build_reservation_message(
		&[0x11; 32],
		&[0x22; 32],
		b"alicebc",
		&[0x33; 65],
		None,
		1749573123,
	);
	assert_eq!(hex::encode(&without), RESERVATION_NO_RESERVED);
}

#[test]
fn link_and_proof_message_match_reference_vectors() {
	let lite = Link::LiteUsername(b"alice.01".to_vec());
	assert_eq!(hex::encode(lite.encode()), "0020616c6963652e3031");
	assert_eq!(
		hex::encode(build_register_proof_message(&[0x44; 32], b"alicebc", &lite)),
		"506fe3afcb13b2e4fd182d49ff165bc9c834f9dd21d0d545eccb925993b68675"
	);

	let standalone = Link::None([0x55; 65]);
	assert_eq!(hex::encode(standalone.encode()), format!("01{}", hex::encode([0x55; 65])));
	assert_eq!(
		hex::encode(build_register_proof_message(&[0x44; 32], b"alicebc", &standalone)),
		"255da65ea6687123d5ac035a438a5c6fa18f7d04f23433611095a0fe58c479ab"
	);
}

/// `blake2b256("product/peopl.paseo/" ‖ index_bytes(3))`, the context the
/// gateway pallet builds from its `peopl` product name and network suffix.
#[test]
fn register_proof_context_is_the_personhood_products_gateway_context() {
	let context = |suffix: &[u8]| register_proof_context(suffix).expect("a dotNS TLD");
	assert_eq!(
		hex::encode(context(b"paseo")),
		"267f497835c695911cb5b719358ec3ba548343882313571735df9be0b8c856f1"
	);
	assert_ne!(context(b"paseo"), context(b"dot"));
}

/// A chain suffix that is not a dotNS TLD names no personhood product. One in
/// upper case is refused rather than folded, since folding would hash other
/// bytes than the pallet does.
#[test]
fn register_proof_context_rejects_a_suffix_that_is_not_a_tld() {
	assert!(register_proof_context(b"pas.eo").is_err());
	assert!(register_proof_context(b"PASEO").is_err());
	assert!(register_proof_context(&[0xff]).is_err());
}

/// The call arguments encode by name against Asset Hub's metadata into the
/// gateway's positional layout: account, label, link.
#[test]
fn register_name_call_args_encode_to_the_reference_layout() {
	use subxt::{Metadata, ext::frame_decode::extrinsics::encode_call_data};

	let metadata =
		Metadata::decode_from(crate::runtime::statement_allowance::ASSET_HUB_TEST_METADATA_BYTES)
			.unwrap();
	let link = Link::LiteUsername(b"alice.01".to_vec());
	let args =
		RegisterNameCallArgs { who: [0x44; 32], label: b"alicebc".to_vec(), link: link.clone() };

	let call =
		encode_call_data("DotnsGateway", "register_name", &args, &metadata, metadata.types())
			.unwrap();

	let arguments = [vec![0x44; 32], b"alicebc".to_vec().encode(), link.encode()].concat();
	assert_eq!(&call[2..], &arguments[..]);
}

/// The registration value encodes by name into the gateway's positional
/// layout: `Some ‖ RegisterFullName ‖ proof ‖ ring index ‖ revision ‖
/// Sr25519 ‖ signature`.
#[test]
fn a_full_name_registration_encodes_as_the_gateway_expects() {
	use subxt::{Metadata, ext::frame_decode::extrinsics::ExtrinsicTypeInfo};

	let metadata =
		Metadata::decode_from(crate::runtime::statement_allowance::ASSET_HUB_TEST_METADATA_BYTES)
			.unwrap();
	let pipeline = metadata.extrinsic_extension_info(Some(0)).unwrap();
	let slot = pipeline
		.extension_ids
		.iter()
		.find(|declared| declared.name == "AsDotnsGateway")
		.unwrap();
	let info = AsDotnsGatewayInfo::RegisterFullName {
		proof: vec![0xEE; 4],
		ring_index: 3,
		revision: 5,
		signature: MultiSignature::Sr25519([0xAB; 64]),
	};

	let encoded = Some(info).encode_as_type(slot.id, metadata.types()).unwrap();

	let expected = [
		vec![0x01, 0x00],
		vec![0xEEu8; 4].encode(),
		3u32.encode(),
		5u32.encode(),
		vec![0x01],
		vec![0xAB; 64],
	]
	.concat();
	assert_eq!(encoded, expected);
}

#[test]
fn namehash_matches_the_reference_derivation() {
	// `cast namehash paseo` and `cast namehash alicebc.paseo`.
	let tld_node = namehash_under(&[0u8; 32], "paseo");
	assert_eq!(
		hex::encode(tld_node),
		"096b436ee9a398429fe33ad4b359bad4398dd74b412ec1dd043c93dfbf581874"
	);
	assert_eq!(
		hex::encode(namehash_under(&tld_node, "alicebc")),
		"d3b106171373cd9fea783acd85f69def1bb2085f81cf5f2a65088b0ce4edd82e"
	);
	assert_eq!(crate::dotns_views::tld_node(".paseo"), tld_node);
	assert_eq!(crate::dotns_views::tld_node("paseo"), tld_node);
}

#[test]
fn account_to_h160_follows_the_revive_mapper() {
	let mut eth_derived = [0x0Fu8; 32];
	eth_derived[20..].fill(0xEE);
	assert_eq!(account_to_h160(&eth_derived), [0x0F; 20]);

	let hashed = account_to_h160(&[0x11; 32]);
	assert_eq!(hashed, keccak_256(&[0x11; 32])[12..]);
}

/// Answers a view of `Call` with `value`.
fn returns<Call: SolCall>(value: Call::Return) -> Result<Vec<u8>, EvmContractError> {
	Ok(Call::abi_encode_returns(&value))
}

/// The view of `Call` that `input` encodes, if it encodes one.
fn decoded<Call: SolCall>(input: &[u8]) -> Option<Call> {
	Call::abi_decode(input).ok()
}

fn view_reverted() -> Result<Vec<u8>, EvmContractError> {
	Err(EvmContractError::Reverted { detail: "(empty)".to_string() })
}

struct RevertingSecondClaimPage {
	first_page: Vec<DotnsPopController::PendingClaim>,
	pending_calls: usize,
}

#[async_trait::async_trait]
impl DotnsTransport for RevertingSecondClaimPage {
	async fn storage(&mut self, key: Vec<u8>) -> Result<Option<Vec<u8>>, DotnsError> {
		panic!("unscripted storage read {}", hex::encode(key));
	}

	async fn view(
		&mut self,
		_dest: &[u8; 20],
		input: Vec<u8>,
	) -> Result<Vec<u8>, EvmContractError> {
		let page = DotnsPopController::pendingClaimsCall::abi_decode(&input)
			.expect("only pending claims are scripted");
		self.pending_calls += 1;
		assert_eq!(page.limit, U256::from(CLAIM_PAGE_LIMIT));
		if page.offset.is_zero() {
			return returns::<DotnsPopController::pendingClaimsCall>(self.first_page.clone());
		}
		assert_eq!(page.offset, U256::from(CLAIM_PAGE_LIMIT));
		Err(EvmContractError::Reverted { detail: "offset past end".to_string() })
	}

	async fn views(
		&mut self,
		_dest: &[u8; 20],
		_inputs: Vec<Vec<u8>>,
	) -> Vec<Result<Vec<u8>, EvmContractError>> {
		unreachable!("this lookup uses individual views")
	}
}

#[test]
fn a_later_pending_claim_page_revert_keeps_complete_earlier_pages() {
	let expected = (0..CLAIM_PAGE_LIMIT)
		.map(|index| format!("claim{index:02}"))
		.collect::<Vec<_>>();
	let mut transport = RevertingSecondClaimPage {
		first_page: expected
			.iter()
			.cloned()
			.map(|label| DotnsPopController::PendingClaim { label, mintedAt: 50 })
			.collect(),
		pending_calls: 0,
	};

	let labels =
		futures::executor::block_on(pending_claim_labels(&mut transport, &[0xc0; 20], &[0xaa; 20]))
			.unwrap();

	assert_eq!(labels, expected);
	assert_eq!(transport.pending_calls, 2);
}

#[test]
fn labels_classify_into_lite_and_full_usernames() {
	futures::executor::block_on(async {
		// Every label the transport is asked about counts as pop-issued
		// unless listed; assertions below separate shape from provenance.
		struct IssuedAll {
			denied: Vec<&'static str>,
		}
		#[async_trait::async_trait]
		impl DotnsTransport for IssuedAll {
			async fn storage(&mut self, _key: Vec<u8>) -> Result<Option<Vec<u8>>, DotnsError> {
				unreachable!("classify_labels reads no storage")
			}
			async fn view(
				&mut self,
				_dest: &[u8; 20],
				input: Vec<u8>,
			) -> Result<Vec<u8>, EvmContractError> {
				if decoded::<DotnsPopController::protocolRegistryCall>(&input).is_some() {
					return returns::<DotnsPopController::protocolRegistryCall>(
						Address::repeat_byte(0x9e),
					);
				}
				if decoded::<ProtocolRegistry::protocolVersionCall>(&input).is_some() {
					return returns::<ProtocolRegistry::protocolVersionCall>("1.1.0".to_string());
				}
				let asked = DotnsPopController::isPopIssuedCall::abi_decode(&input)
					.expect("only isPopIssued and the release are scripted");
				returns::<DotnsPopController::isPopIssuedCall>(
					!self.denied.contains(&asked.label.as_str()),
				)
			}

			async fn views(
				&mut self,
				_dest: &[u8; 20],
				_inputs: Vec<Vec<u8>>,
			) -> Vec<Result<Vec<u8>, EvmContractError>> {
				unreachable!("this lookup uses individual views")
			}
		}
		let identity = |lite: Option<&str>, full: Option<&str>| {
			Some(DotnsIdentity {
				lite_username: lite.map(str::to_owned),
				full_username: full.map(str::to_owned),
			})
		};
		let controller = [0xAA; 20];
		let mut all = IssuedAll { denied: vec![] };

		assert_eq!(
			classify_labels(&mut all, &controller, &ACCOUNT, ["alice.01", "myproject"]).await.unwrap(),
			identity(Some("alice.01"), Some("myproject"))
		);

		// The lite stem is letters only (`isLitePersonLabel`): a digit or
		// hyphen in the stem is not a lite label. The flat spelling is an
		// ordinary label, and dotted non-lite labels are subnames.
		assert_eq!(
			classify_labels(
				&mut all,
				&controller,
				&ACCOUNT,
				["app.web3app", "sub.alice.01", "aé.01", "a2b.34", "-x.01", "alice01"],
			)
			.await
			.unwrap(),
			identity(None, Some("alice01"))
		);

		assert_eq!(
			classify_labels(&mut all, &controller, &ACCOUNT, Vec::<String>::new()).await.unwrap(),
			None
		);

		// Provenance gates every slot: a perfectly shaped label the
		// controller did not issue is skipped.
		let mut denying = IssuedAll { denied: vec!["app.42", "squatter"] };
		assert_eq!(
			classify_labels(
				&mut denying,
				&controller,
				&ACCOUNT,
				["app.42", "squatter", "alice.01", "myproject"],
			)
			.await
			.unwrap(),
			identity(Some("alice.01"), Some("myproject"))
		);
		// An account whose labels are all unissued has no identity.
		assert_eq!(
			classify_labels(&mut denying, &controller, &ACCOUNT, ["app.42", "squatter"])
				.await
				.unwrap(),
			None
		);

		// Hostile store data is dropped before the provenance read: the
		// transport panics on storage and asserts the selector, so reaching
		// it with garbage would fail loudly.
		assert_eq!(
			classify_labels(
				&mut all,
				&controller,
				&ACCOUNT,
				[
					"a".repeat(5000),
					"admin\r\nx".to_string(),
					"a\0b".to_string(),
					"\x1b[31mred\x1b[0m".to_string(),
					"<img src=x onerror=alert(1)>".to_string(),
					"Upper".to_string(),
				],
			)
			.await
			.unwrap(),
			None
		);

		// The 63-octet DNS bound is the cut-off for full labels; the lite
		// dotted form is capped by the 32-byte gateway bound.
		let longest = "a".repeat(63);
		assert_eq!(
			classify_labels(&mut all, &controller, &ACCOUNT, [longest.as_str()]).await.unwrap(),
			identity(None, Some(&longest))
		);
		assert_eq!(classify_labels(&mut all, &controller, &ACCOUNT, ["a".repeat(64)]).await.unwrap(), None);
		let oversized = format!("{}.01", "a".repeat(30));
		assert_eq!(classify_labels(&mut all, &controller, &ACCOUNT, [oversized]).await.unwrap(), None);

		// One digit after the dot is not lite format; three digits neither.
		for wrong in ["alice.1", "alice.012"] {
			assert_eq!(classify_labels(&mut all, &controller, &ACCOUNT, [wrong]).await.unwrap(), None);
		}
	});
}

#[test]
fn label_validators_follow_the_contract_rules() {
	assert!(is_full_person_label("alicebc"));
	assert!(is_full_person_label(&"a".repeat(32)));
	assert!(!is_full_person_label("web3-app"), "no digits or hyphens");
	assert!(!is_full_person_label("alice01"));
	assert!(!is_full_person_label("Alice"));
	assert!(!is_full_person_label(""));

	// PopRules: five letters or fewer are governance-reserved; longer
	// bases can be registered and reserved alike.
	assert!(is_registrable_full_label("george"));
	assert!(is_registrable_full_label("georgeabc"));
	assert!(is_registrable_full_label(&"a".repeat(32)));
	assert!(!is_registrable_full_label("alice"));
	assert!(!is_full_person_label("alice.bc"));
	assert!(!is_full_person_label("-alice"));
	assert!(!is_full_person_label(&"a".repeat(33)));

	assert!(is_dotted_lite_username("alice.01"));
	// The stem is letters only (`isLitePersonLabel`): digits and hyphens
	// in the stem are not lite labels.
	assert!(!is_dotted_lite_username("a2b.34"));
	assert!(!is_dotted_lite_username("a-b.34"));
	assert!(!is_dotted_lite_username("alice01"));
	assert!(!is_dotted_lite_username("alice.1"));
	assert!(!is_dotted_lite_username("alice.012"));
	assert!(!is_dotted_lite_username("a.lice.01"));
	assert!(!is_dotted_lite_username(".01"));
	// The 32-byte gateway bound applies to the dotted form: a 29-char stem
	// (32 bytes dotted) fits, a 30-char stem (33 bytes) does not.
	assert!(is_dotted_lite_username(&format!("{}.01", "a".repeat(29))));
	assert!(!is_dotted_lite_username(&format!("{}.01", "a".repeat(30))));
}

/// A transport for controller discovery: `DispatcherAddress` holds `stored`,
/// and `TARGET()` / `protocolRegistry()` answer with scripted results.
struct ScriptedDiscovery {
	stored: [u8; 20],
	target: fn() -> Result<Vec<u8>, EvmContractError>,
	protocol_registry: fn() -> Result<Vec<u8>, EvmContractError>,
}

#[async_trait::async_trait]
impl DotnsTransport for ScriptedDiscovery {
	async fn storage(&mut self, _key: Vec<u8>) -> Result<Option<Vec<u8>>, DotnsError> {
		Ok(Some(self.stored.to_vec()))
	}

	async fn view(
		&mut self,
		_dest: &[u8; 20],
		input: Vec<u8>,
	) -> Result<Vec<u8>, EvmContractError> {
		if decoded::<RootGatewayDispatcher::TARGETCall>(&input).is_some() {
			(self.target)()
		} else if decoded::<DotnsPopController::protocolRegistryCall>(&input).is_some() {
			(self.protocol_registry)()
		} else if decoded::<DotnsPopController::pendingClaimsCall>(&input).is_some() {
			returns::<DotnsPopController::pendingClaimsCall>(Vec::new())
		} else {
			panic!("unscripted view {}", hex::encode(input));
		}
	}

	async fn views(
		&mut self,
		_dest: &[u8; 20],
		_inputs: Vec<Vec<u8>>,
	) -> Vec<Result<Vec<u8>, EvmContractError>> {
		unreachable!("this lookup uses individual views")
	}
}

fn address_answer(byte: u8) -> Result<Vec<u8>, EvmContractError> {
	returns::<RootGatewayDispatcher::TARGETCall>(Address::repeat_byte(byte))
}

#[test]
fn discovery_follows_target_when_the_stored_address_is_a_dispatcher() {
	let mut transport = ScriptedDiscovery {
		stored: [0xdd; 20],
		target: || address_answer(0xcc),
		protocol_registry: view_reverted,
	};
	let found =
		futures::executor::block_on(discover_pop_controller(&mut transport)).expect("discovery");
	assert_eq!(found, Some([0xcc; 20]), "TARGET() names the controller");
}

#[test]
fn discovery_uses_the_stored_address_once_the_pallet_points_at_the_controller() {
	let mut transport = ScriptedDiscovery {
		stored: [0xcc; 20],
		target: || panic!("must not probe the dispatcher view"),
		protocol_registry: || address_answer(0x9e),
	};
	let found =
		futures::executor::block_on(discover_pop_controller(&mut transport)).expect("discovery");
	assert_eq!(
		found,
		Some([0xcc; 20]),
		"protocolRegistry() answers, so the stored address is the controller"
	);
}

#[test]
fn discovery_reports_an_address_that_is_neither() {
	let mut transport = ScriptedDiscovery {
		stored: [0xab; 20],
		target: view_reverted,
		protocol_registry: view_reverted,
	};
	let err =
		futures::executor::block_on(discover_pop_controller(&mut transport)).expect_err("neither");
	assert!(err.to_string().contains("neither protocolRegistry() nor"), "{err}");
}

#[test]
fn discovery_separates_a_failed_confirmation_from_a_wrong_contract() {
	let mut transport = ScriptedDiscovery {
		stored: [0xdd; 20],
		target: || {
			Err(EvmContractError::Simulation(subxt::Error::other_str("node unreachable").into()))
		},
		protocol_registry: view_reverted,
	};
	let err =
		futures::executor::block_on(discover_pop_controller(&mut transport)).expect_err("failure");
	std::assert_matches!(
		err,
		DotnsError::DispatcherTarget(DotnsCallError::View(EvmContractError::Simulation(reason)))
			if reason.to_string() == "Other error: node unreachable"
	);
}

#[test]
fn registry_reads_propagate_a_transport_failure_instead_of_guessing() {
	let mut transport = ScriptedDiscovery {
		stored: [0xcc; 20],
		target: || panic!("must not fall back on a transport failure"),
		protocol_registry: || {
			Err(EvmContractError::Simulation(subxt::Error::other_str("node unreachable").into()))
		},
	};
	for error in [
		futures::executor::block_on(discover_pop_controller(&mut transport)).unwrap_err(),
		futures::executor::block_on(resolve_labels(&mut transport, &[0xcc; 20], &[0xaa; 32]))
			.unwrap_err(),
	] {
		std::assert_matches!(
			error,
			DotnsError::ProtocolRegistry(DotnsCallError::View(EvmContractError::Simulation(reason)))
				if reason.to_string() == "Other error: node unreachable"
		);
	}
}

/// A transport answering views by selector: `tld()` with a scripted
/// result, `get(bytes32)` with a registry address, `recordExists(bytes32)`
/// with a scripted bool.
struct ScriptedTld {
	tld: fn() -> Result<Vec<u8>, EvmContractError>,
	dot_record_exists: bool,
}

#[async_trait::async_trait]
impl DotnsTransport for ScriptedTld {
	async fn storage(&mut self, _key: Vec<u8>) -> Result<Option<Vec<u8>>, DotnsError> {
		Ok(None)
	}

	async fn view(
		&mut self,
		_dest: &[u8; 20],
		input: Vec<u8>,
	) -> Result<Vec<u8>, EvmContractError> {
		if decoded::<ProtocolRegistry::tldCall>(&input).is_some() {
			(self.tld)()
		} else if decoded::<ProtocolRegistry::getCall>(&input).is_some() {
			returns::<ProtocolRegistry::getCall>(Address::repeat_byte(0xd0))
		} else if let Some(asked) = decoded::<DotnsRegistry::recordExistsCall>(&input) {
			assert_eq!(asked.node, tld_node(TLD_WITHOUT_VIEW));
			returns::<DotnsRegistry::recordExistsCall>(self.dot_record_exists)
		} else {
			panic!("unscripted view {}", hex::encode(input));
		}
	}

	async fn views(
		&mut self,
		_dest: &[u8; 20],
		_inputs: Vec<Vec<u8>>,
	) -> Vec<Result<Vec<u8>, EvmContractError>> {
		unreachable!("this lookup uses individual views")
	}
}

#[test]
fn the_tld_falls_back_only_when_the_view_reverts_and_the_record_exists() {
	let registry = [0x9e; 20];
	let reverted = view_reverted;

	let served = futures::executor::block_on(network_tld(
		&mut ScriptedTld {
			tld: || returns::<ProtocolRegistry::tldCall>(".paseo".to_string()),
			dot_record_exists: false,
		},
		&registry,
	));
	assert_eq!(served.unwrap(), ".paseo");

	// The fallback is verified: the registry must hold the ".dot" record.
	let verified = futures::executor::block_on(network_tld(
		&mut ScriptedTld { tld: reverted, dot_record_exists: true },
		&registry,
	));
	assert_eq!(verified.unwrap(), TLD_WITHOUT_VIEW);

	let unverified = futures::executor::block_on(network_tld(
		&mut ScriptedTld { tld: reverted, dot_record_exists: false },
		&registry,
	));
	assert!(unverified.is_err(), "{unverified:?}");

	// A transport failure is not an answer: no guessing.
	let failed = futures::executor::block_on(network_tld(
		&mut ScriptedTld {
			tld: || Err(EvmContractError::Simulation(subxt::Error::other_str("timed out").into())),
			dot_record_exists: true,
		},
		&registry,
	));
	assert!(failed.is_err(), "{failed:?}");
}

/// The full availability walk, scripted: tld → get(registrar) → exists, then
/// from dotNS 2.0.1 → get(nameWhitelist) → granteeOfNode.
struct ScriptedAvailability {
	exists: fn() -> Result<Vec<u8>, EvmContractError>,
	release: &'static str,
	whitelist: Address,
	grantee: Address,
	release_reads: usize,
}

impl ScriptedAvailability {
	fn new(exists: fn() -> Result<Vec<u8>, EvmContractError>) -> Self {
		Self {
			exists,
			release: "1.1.0",
			whitelist: Address::repeat_byte(0x77),
			grantee: Address::ZERO,
			release_reads: 0,
		}
	}
}

#[async_trait::async_trait]
impl DotnsTransport for ScriptedAvailability {
	async fn storage(&mut self, _key: Vec<u8>) -> Result<Option<Vec<u8>>, DotnsError> {
		Ok(None)
	}

	async fn view(
		&mut self,
		dest: &[u8; 20],
		input: Vec<u8>,
	) -> Result<Vec<u8>, EvmContractError> {
		let node = namehash_under(&tld_node(".paseo"), "george");
		if decoded::<DotnsPopController::protocolRegistryCall>(&input).is_some() {
			returns::<DotnsPopController::protocolRegistryCall>(Address::repeat_byte(0x9e))
		} else if decoded::<ProtocolRegistry::tldCall>(&input).is_some() {
			returns::<ProtocolRegistry::tldCall>(".paseo".to_string())
		} else if decoded::<ProtocolRegistry::protocolVersionCall>(&input).is_some() {
			self.release_reads += 1;
			returns::<ProtocolRegistry::protocolVersionCall>(self.release.to_string())
		} else if let Some(asked) = decoded::<ProtocolRegistry::getCall>(&input) {
			if asked.key == B256::right_padding_from(b"nameWhitelist") {
				returns::<ProtocolRegistry::getCall>(self.whitelist)
			} else {
				returns::<ProtocolRegistry::getCall>(Address::repeat_byte(0xd1))
			}
		} else if let Some(asked) = decoded::<DotnsRegistrar::existsCall>(&input) {
			assert_eq!(asked.tokenId, U256::from_be_bytes(node));
			(self.exists)()
		} else if let Some(asked) = decoded::<NameWhitelist::granteeOfNodeCall>(&input) {
			assert_eq!(*dest, self.whitelist.into_array(), "the grant lives on the whitelist");
			assert_eq!(asked.node, B256::from(node));
			returns::<NameWhitelist::granteeOfNodeCall>(self.grantee)
		} else {
			panic!("unscripted view {}", hex::encode(input));
		}
	}

	async fn views(
		&mut self,
		_dest: &[u8; 20],
		_inputs: Vec<Vec<u8>>,
	) -> Vec<Result<Vec<u8>, EvmContractError>> {
		unreachable!("this lookup uses individual views")
	}
}

/// `available` must fail closed: a registrar that reverts (a wrong or
/// undeployed entry) is an error, never "available", or the already-minted
/// guard would pass for every name.
#[test]
fn availability_fails_closed_when_the_registrar_does_not_answer() {
	let controller = [0xc0; 20];
	let run = |exists: fn() -> Result<Vec<u8>, EvmContractError>| {
		futures::executor::block_on(label_available(
			&mut ScriptedAvailability::new(exists),
			&controller,
			"george",
		))
	};

	assert!(run(|| returns::<DotnsRegistrar::existsCall>(false)).unwrap());
	assert!(!run(|| returns::<DotnsRegistrar::existsCall>(true)).unwrap());
	let reverted = run(view_reverted);
	assert!(reverted.is_err(), "{reverted:?}");
	let failed =
		run(|| Err(EvmContractError::Simulation(subxt::Error::other_str("timed out").into())));
	assert!(failed.is_err(), "{failed:?}");
}

/// From dotNS 2.0.1 the gateway refuses a granted name for every account, so
/// reporting it available would send the user into a registration that
/// reverts. Before that release the gateway ignores grants.
#[test]
fn a_granted_name_is_unavailable_from_dotns_2_0_1() {
	let controller = [0xc0; 20];
	let available = |transport: &mut ScriptedAvailability| {
		futures::executor::block_on(label_available(transport, &controller, "george")).unwrap()
	};
	let unminted = || returns::<DotnsRegistrar::existsCall>(false);
	let granted = |release| ScriptedAvailability {
		release,
		grantee: Address::repeat_byte(0x33),
		..ScriptedAvailability::new(unminted)
	};

	assert!(!available(&mut granted("2.0.1")), "a live grant reserves the name on 2.0.1");
	assert!(available(&mut granted("1.1.0")), "the 1.1.0 gateway issues a granted name");
	assert!(
		available(&mut ScriptedAvailability { release: "2.0.1", ..ScriptedAvailability::new(unminted) }),
		"a name without a grant stays available on 2.0.1"
	);
	assert!(
		available(&mut ScriptedAvailability {
			release: "2.0.1",
			whitelist: Address::ZERO,
			..ScriptedAvailability::new(unminted)
		}),
		"a network without a whitelist has no grants"
	);

	let mut minted = granted("2.0.1");
	minted.exists = || returns::<DotnsRegistrar::existsCall>(true);
	assert!(!available(&mut minted), "a minted name is taken whatever its grant");
	assert_eq!(minted.release_reads, 0, "a minted name is taken whatever the release");
}

/// The classification walk from dotNS 2.0.1: every label is issued, and the
/// registry reports `owners` per node.
struct ScriptedOwnership {
	release: &'static str,
	owners: Vec<([u8; 32], Address)>,
	owner_reads: usize,
}

#[async_trait::async_trait]
impl DotnsTransport for ScriptedOwnership {
	async fn storage(&mut self, _key: Vec<u8>) -> Result<Option<Vec<u8>>, DotnsError> {
		unreachable!("classify_labels reads no storage")
	}

	async fn view(
		&mut self,
		dest: &[u8; 20],
		input: Vec<u8>,
	) -> Result<Vec<u8>, EvmContractError> {
		if decoded::<DotnsPopController::isPopIssuedCall>(&input).is_some() {
			returns::<DotnsPopController::isPopIssuedCall>(true)
		} else if decoded::<DotnsPopController::protocolRegistryCall>(&input).is_some() {
			returns::<DotnsPopController::protocolRegistryCall>(Address::repeat_byte(0x9e))
		} else if decoded::<ProtocolRegistry::protocolVersionCall>(&input).is_some() {
			returns::<ProtocolRegistry::protocolVersionCall>(self.release.to_string())
		} else if decoded::<ProtocolRegistry::tldCall>(&input).is_some() {
			returns::<ProtocolRegistry::tldCall>(".paseo".to_string())
		} else if let Some(asked) = decoded::<ProtocolRegistry::getCall>(&input) {
			assert_eq!(asked.key, B256::right_padding_from(b"registry"), "owners live on the registry");
			returns::<ProtocolRegistry::getCall>(Address::repeat_byte(0xd2))
		} else if let Some(asked) = decoded::<DotnsRegistry::ownerCall>(&input) {
			assert_eq!(*dest, [0xd2; 20], "the owner is read from the registry component");
			self.owner_reads += 1;
			let owner = self
				.owners
				.iter()
				.find(|(node, _)| B256::from(*node) == asked.node)
				.map_or(Address::ZERO, |(_, owner)| *owner);
			returns::<DotnsRegistry::ownerCall>(owner)
		} else {
			panic!("unscripted view {}", hex::encode(input));
		}
	}

	async fn views(
		&mut self,
		_dest: &[u8; 20],
		_inputs: Vec<Vec<u8>>,
	) -> Vec<Result<Vec<u8>, EvmContractError>> {
		unreachable!("this lookup uses individual views")
	}
}

/// From dotNS 2.0.1 governance can revoke an issued name and the gateway can
/// issue it again, while the first holder's label store still lists it. Only
/// the account that owns the node may show it as a username.
#[test]
fn from_dotns_2_0_1_a_username_needs_the_account_to_own_its_node() {
	let controller = [0xc0; 20];
	let holder = Address::from(account_to_h160(&ACCOUNT));
	let tld = tld_node(".paseo");
	let lite_node = namehash_under(&namehash_under(&tld, "42"), "alice");
	let full_node = namehash_under(&tld, "georgebc");
	let reissued_node = namehash_under(&tld, "taken");
	let classify = |transport: &mut ScriptedOwnership| {
		futures::executor::block_on(classify_labels(
			transport,
			&controller,
			&ACCOUNT,
			["taken", "alice.42", "georgebc"],
		))
		.unwrap()
	};
	let owners = vec![
		(lite_node, holder),
		(full_node, holder),
		(reissued_node, Address::repeat_byte(0x55)),
	];

	let mut on_2_0_1 = ScriptedOwnership { release: "2.0.1", owners: owners.clone(), owner_reads: 0 };
	assert_eq!(
		classify(&mut on_2_0_1),
		Some(DotnsIdentity {
			lite_username: Some("alice.42".to_string()),
			full_username: Some("georgebc".to_string()),
		})
	);

	let mut on_1_1_0 = ScriptedOwnership { release: "1.1.0", owners, owner_reads: 0 };
	assert_eq!(
		classify(&mut on_1_1_0),
		Some(DotnsIdentity {
			lite_username: Some("alice.42".to_string()),
			full_username: Some("taken".to_string()),
		})
	);
	assert_eq!(on_1_1_0.owner_reads, 0, "1.1.0 cannot revoke an issued name, so nothing is read");
}

#[test]
fn store_labels_lose_the_network_tld_and_subnames_are_dropped() {
	assert_eq!(bare_store_label("alice01.paseo", ".paseo"), Some("alice01"));
	assert_eq!(bare_store_label("alice01.dot", ".dot"), Some("alice01"));
	// Wrong TLD, subname, or nothing left after the TLD.
	assert_eq!(bare_store_label("alice01.dot", ".paseo"), None);
	assert_eq!(bare_store_label("app.alice.paseo", ".paseo"), None);
	assert_eq!(bare_store_label(".paseo", ".paseo"), None);
	// A dotted lite label survives the strip; other dotted remainders
	// stay subnames.
	assert_eq!(bare_store_label("alice.01.paseo", ".paseo"), Some("alice.01"));
	assert_eq!(bare_store_label("sub.alice.01.paseo", ".paseo"), None);
	// An empty TLD leaves bare labels as they are.
	assert_eq!(bare_store_label("alice01", ""), Some("alice01"));
}

#[test]
fn storage_keys_have_the_expected_layout() {
	// Blake2_128Concat over the SCALE-encoded BaseLabel (compact length ‖ bytes).
	let owner_key = lite_label_owner_key(b"alice.01");
	let encoded = [&[0x20u8][..], b"alice.01"].concat();
	assert_eq!(
		&owner_key[..32],
		[twox_128(b"DotnsGateway").as_slice(), twox_128(b"LiteLabelOwner").as_slice(),].concat()
	);
	assert_eq!(&owner_key[32..48], &blake2_128(&encoded));
	assert_eq!(&owner_key[48..], &encoded);

	let alias_key = account_alias_key(&[0x11; 32]);
	let prefix =
		[twox_128(b"DotnsGateway").as_slice(), twox_128(b"AccountAlias").as_slice()].concat();
	assert_eq!(&alias_key[..32], prefix.as_slice());
	// Blake2_128Concat over the raw account bytes.
	assert_eq!(&alias_key[48..], &[0x11; 32]);

	// The key Asset Hub's own metadata derives for this account.
	assert_eq!(
		hex::encode(account_names_key(&[0x11; 32])),
		"57ca9018d648b40a8286a471e82c3808de072516e985ec03dec70088d3f16ce37f9c299f1d9bbe856fbf2c98f0f914351111111111111111111111111111111111111111111111111111111111111111"
	);

	assert_eq!(dispatcher_address_key().len(), 32);
	assert_eq!(timestamp_now_key().len(), 32);
}

/// A personhood name's reservation queue, scripted: the entries from the
/// front, and `MAX_QUEUE_STEPS_PER_CALL` where the controller has it.
struct ScriptedQueue {
	entries: Vec<([u8; 20], u64)>,
	max_steps: Option<u64>,
}

const QUEUE_HEAD: u64 = 7;
const DURATION: u64 = 1_000;
const NOW: u64 = 10_000;
const LIVE: u64 = NOW - 10;
const EXPIRED: u64 = NOW - DURATION - 1;
const CLAIMANT: [u8; 20] = [0xc1; 20];
const OTHER: [u8; 20] = [0x07; 20];
const LEFT: [u8; 20] = [0u8; 20];

#[async_trait::async_trait]
impl DotnsTransport for ScriptedQueue {
	async fn storage(&mut self, key: Vec<u8>) -> Result<Option<Vec<u8>>, DotnsError> {
		panic!("unscripted storage read {}", hex::encode(key));
	}

	async fn views(
		&mut self,
		_dest: &[u8; 20],
		_inputs: Vec<Vec<u8>>,
	) -> Vec<Result<Vec<u8>, EvmContractError>> {
		unreachable!("this lookup uses individual views")
	}

	async fn view(
		&mut self,
		_dest: &[u8; 20],
		input: Vec<u8>,
	) -> Result<Vec<u8>, EvmContractError> {
		let labelhash = B256::from(keccak_256(b"george"));
		if let Some(call) = decoded::<DotnsPopController::reservationMetaCall>(&input) {
			assert_eq!(call.labelhash, labelhash);
			let tail = QUEUE_HEAD + u64::try_from(self.entries.len()).expect("small queue");
			returns::<DotnsPopController::reservationMetaCall>(
				DotnsPopController::reservationMetaReturn { head: QUEUE_HEAD, tail },
			)
		} else if decoded::<DotnsPopController::reservationDurationCall>(&input).is_some() {
			returns::<DotnsPopController::reservationDurationCall>(DURATION)
		} else if decoded::<DotnsPopController::MAX_QUEUE_STEPS_PER_CALLCall>(&input).is_some() {
			match self.max_steps {
				Some(steps) => {
					returns::<DotnsPopController::MAX_QUEUE_STEPS_PER_CALLCall>(U256::from(steps))
				},
				None => view_reverted(),
			}
		} else if let Some(call) = decoded::<DotnsPopController::reservationEntryCall>(&input) {
			assert_eq!(call.labelhash, labelhash);
			let position = usize::try_from(call.index - QUEUE_HEAD).expect("small queue");
			let (owner, joined_at) = self.entries[position];
			returns::<DotnsPopController::reservationEntryCall>(
				DotnsPopController::reservationEntryReturn {
					entryOwner: Address::from(owner),
					joinedAt: joined_at,
				},
			)
		} else {
			panic!("unscripted view {}", hex::encode(input));
		}
	}
}

/// A claim the queue refuses reverts, and the revert discards the clearing it
/// did, so the caller has to know before submitting: who holds the name, or
/// that the queue must be cleared first. An active user behind expired entries
/// still holds it.
#[test]
fn claim_blocker_follows_the_controller_queue_rule() {
	let run = |entries: Vec<([u8; 20], u64)>, max_steps: Option<u64>| {
		futures::executor::block_on(claim_blocker(
			&mut ScriptedQueue { entries, max_steps },
			&[0xc0; 20],
			"george",
			&CLAIMANT,
			NOW,
		))
		.expect("scripted queue")
	};
	let dead = |count| vec![(OTHER, EXPIRED); count];

	assert_eq!(run(vec![], Some(4)), None);
	assert_eq!(run(vec![(CLAIMANT, LIVE)], Some(4)), None);
	assert_eq!(run([dead(4), vec![(CLAIMANT, LIVE)]].concat(), Some(4)), None);
	assert_eq!(
		run([dead(5), vec![(CLAIMANT, LIVE)]].concat(), Some(4)),
		Some(ClaimBlocker::ClearFirst { dead: 5 })
	);
	assert_eq!(
		run(vec![(OTHER, EXPIRED), (LEFT, 0), (OTHER, LIVE), (CLAIMANT, LIVE)], Some(4)),
		Some(ClaimBlocker::HeldBy(OTHER))
	);
	// An emptied entry is dead even while its `joinedAt` is live.
	assert_eq!(
		run([vec![(LEFT, LIVE); 5], vec![(CLAIMANT, LIVE)]].concat(), Some(4)),
		Some(ClaimBlocker::ClearFirst { dead: 5 })
	);
	// The claim stops at the claimant's own reservation, so nothing behind it counts.
	assert_eq!(run([vec![(CLAIMANT, LIVE)], dead(5)].concat(), Some(4)), None);
	assert_eq!(run(vec![(CLAIMANT, LIVE), (OTHER, LIVE)], Some(4)), None);
	assert_eq!(run(dead(4), Some(4)), None);
	assert_eq!(run(dead(5), Some(4)), Some(ClaimBlocker::ClearFirst { dead: 5 }));
	assert_eq!(run(vec![(CLAIMANT, NOW - DURATION)], Some(4)), None);
	// dotNS 1.0.0 has no step limit: the claim clears every dead entry itself.
	assert_eq!(run([dead(9), vec![(CLAIMANT, LIVE)]].concat(), None), None);
	assert_eq!(run(dead(9), None), None);
	assert_eq!(
		run([dead(9), vec![(OTHER, LIVE), (CLAIMANT, LIVE)]].concat(), None),
		Some(ClaimBlocker::HeldBy(OTHER))
	);
}

/// The clearing call targets `expireReservation(string)` with the bare label.
#[test]
fn expire_reservation_call_encodes_the_label() {
	let call =
		DotnsPopController::expireReservationCall::abi_decode(&expire_reservation_call("george"))
			.expect("expireReservation calldata");
	assert_eq!(call.label, "george");
}
