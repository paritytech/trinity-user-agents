use super::*;
use crate::test_support::{
	sign_test_descriptor, test_descriptor, test_descriptor_chain, test_stack_pointer,
};

const POLKADOT_PEOPLE: [u8; 32] = [
	0x67, 0xfa, 0x17, 0x7a, 0x09, 0x7b, 0xfa, 0x18, 0xf7, 0x7e, 0xa9, 0x5a, 0xb5, 0x6e, 0x9b, 0xcd,
	0xfe, 0xb0, 0xe5, 0xb8, 0xa4, 0x0e, 0x46, 0x29, 0x8b, 0xb9, 0x3e, 0x16, 0xb6, 0xfc, 0x50, 0x08,
];

const POLKADOT_ASSET_HUB: [u8; 32] = [
	0x68, 0xd5, 0x6f, 0x15, 0xf8, 0x5d, 0x31, 0x36, 0x97, 0x0e, 0xc1, 0x69, 0x46, 0x04, 0x0b, 0xc1,
	0x75, 0x26, 0x54, 0xe9, 0x06, 0x14, 0x7f, 0x7e, 0x43, 0xe9, 0xd5, 0x39, 0xd7, 0xc3, 0xde, 0x2f,
];

/// A build that reserves two genesis hashes and the `testnet` TLD.
fn reserving_extras() -> ReservedValuesPolicy {
	ReservedValuesPolicy {
		allowed: false,
		extra_genesis_hashes: vec![[0xe5; 32], [0xd4; 32]],
		extra_tlds: vec!["testnet".to_string()],
	}
}

/// A `paseo` descriptor that also names `genesis_hash` under a role the core
/// never reads.
fn with_an_unread_role(genesis_hash: [u8; 32]) -> serde_json::Value {
	let mut descriptor = test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	descriptor["chains"]
		.as_array_mut()
		.expect("chains is an array")
		.push(test_descriptor_chain("Collectives", genesis_hash, Some(1001)));
	descriptor
}

fn bundled(
	descriptor: &serde_json::Value,
	reserved_values: &ReservedValuesPolicy,
) -> Result<Stack, StackError> {
	let (link, bytes) = sign_test_descriptor(descriptor);
	let pointer = Pointer::from_link(&link).expect("test link is a stack link");
	Stack::bundled(&pointer, &bytes, reserved_values)
}

/// A stack on `tld`, allowed reserved values so that it may be on `dot`.
fn on(tld: &str) -> Stack {
	crate::test_support::test_stack(tld, [0xa1; 32], [0xb2; 32], [0xc3; 32])
}

fn identity() -> StackIdentity {
	StackIdentity { id: "stack".to_string(), generation: "generation".to_string() }
}

fn info(
	stack: &Stack,
	chain: ChainIdentifier,
) -> Result<RemoteChainInfoResponse, RemoteChainInfoError> {
	stack.chain_info(&RemoteChainInfoRequest { chain })
}

/// `get_chain_info` answers from the descriptor, so every host reports the
/// same chains and network for a stack.
#[test]
fn a_bundled_stack_answers_get_chain_info_from_its_descriptor() {
	let stack = bundled(
		&test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]),
		&ReservedValuesPolicy::default(),
	)
	.expect("stack is valid");

	let response = |chain, genesis_hash| {
		Ok(RemoteChainInfoResponse { network: "paseo".to_string(), chain, genesis_hash })
	};
	assert_eq!(
		[
			ChainIdentifier::Relay,
			ChainIdentifier::People,
			ChainIdentifier::Bulletin,
			ChainIdentifier::AssetHub
		]
		.map(|chain| info(&stack, chain)),
		[
			response(ChainIdentifier::Relay, [0x01; 32]),
			response(ChainIdentifier::People, [0xa1; 32]),
			response(ChainIdentifier::Bulletin, [0xb2; 32]),
			response(ChainIdentifier::AssetHub, [0xc3; 32]),
		]
	);
}

/// A stack allowed reserved values is pinned to its bundled copy, and only its
/// key ties a later copy to that copy's publisher, so it must be signed. Any
/// other stack may be unsigned, as a local previewnet-engine network is, and
/// runs from the plain copy its build ships.
#[test]
fn only_a_stack_allowed_reserved_values_must_be_signed() {
	let plain = serde_json::to_vec(&test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]))
		.expect("a JSON value serialises");
	let tld_under = |policy: ReservedValuesPolicy| {
		Stack::bundled(&test_stack_pointer(None), &plain, &policy)
			.map(|stack| stack.tld().to_string())
	};

	assert_eq!(
		[ReservedValuesPolicy::default(), ReservedValuesPolicy::ALLOWED].map(tld_under),
		[Ok("paseo".to_string()), Err(StackError::Unsigned)],
	);
}

/// The pointer's key is the trust anchor: a copy signed by any other key does
/// not start.
#[test]
fn a_copy_signed_by_another_key_is_refused() {
	let (_, bytes) =
		sign_test_descriptor(&test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]));
	let other_key = test_stack_pointer(Some(&[0x42; 32]));

	let refused = Stack::bundled(&other_key, &bytes, &ReservedValuesPolicy::default())
		.expect_err("another key's copy");
	std::assert_matches!(
		&refused, StackError::Descriptor(error) if error.code() == "bad-signature",
		"{refused:?}"
	);
}

/// dotNS is read from Asset Hub, SSO runs over People and in-core preimages go
/// to Bulletin, so a stack without any one of them cannot start a host.
#[test]
fn a_stack_without_asset_hub_people_or_bulletin_is_refused() {
	let without = |role: &str| {
		let mut descriptor = test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
		descriptor["chains"]
			.as_array_mut()
			.expect("chains is an array")
			.retain(|chain| chain["role"] != role);
		bundled(&descriptor, &ReservedValuesPolicy::default())
	};

	assert_eq!(
		[without("AssetHub"), without("People"), without("Bulletin")],
		[ChainIdentifier::AssetHub, ChainIdentifier::People, ChainIdentifier::Bulletin]
			.map(|chain| Err(StackError::MissingChain { chain })),
	);
}

/// Product names end in the stack's TLD, so it has to be a label dotNS could
/// register.
#[test]
fn a_tld_that_is_not_a_dns_label_is_refused() {
	let chains = StackChains {
		relay: None,
		asset_hub: [0xc3; 32],
		people: [0xa1; 32],
		bulletin: [0xb2; 32],
	};
	let tlds = ["", ".paseo", "Paseo", "pa.seo", "-paseo"];

	assert_eq!(
		tlds.map(|tld| Stack::new(
			identity(),
			"paseo".into(),
			tld.into(),
			chains.clone(),
			Vec::new(),
			&ReservedValuesPolicy::ALLOWED
		)),
		tlds.map(|tld| Err(StackError::InvalidTld { tld: tld.into() })),
	);
}

/// Share hosts end in `.li`, and every name under `localhost` resolves to the
/// local machine (RFC 6761), so a product under either TLD would not reach its
/// dotNS content. The error says which, whether the stack comes from a
/// descriptor or from parts.
#[test]
fn a_tld_whose_names_mean_something_else_is_refused() {
	let chains = StackChains {
		relay: None,
		asset_hub: [0xc3; 32],
		people: [0xa1; 32],
		bulletin: [0xb2; 32],
	};
	let refusal = |tld: &str| {
		let from_parts = Stack::new(
			identity(),
			"paseo".into(),
			tld.into(),
			chains.clone(),
			Vec::new(),
			&ReservedValuesPolicy::ALLOWED,
		);
		let bundled = bundled(
			&test_descriptor(tld, [0xa1; 32], [0xb2; 32], [0xc3; 32]),
			&ReservedValuesPolicy::default(),
		);
		[from_parts.err(), bundled.err()].map(|error| error.map(|error| error.to_string()))
	};

	let li = Some(r#"stack tld "li" is reserved: share hosts end in .li"#.to_string());
	let localhost = Some(
		r#"stack tld "localhost" is reserved: every name under localhost resolves to the local machine"#
			.to_string(),
	);
	assert_eq!(
		[refusal("li"), refusal("localhost")],
		[[li.clone(), li], [localhost.clone(), localhost]]
	);
}

/// A fork with its own TLD runs products under it, reads a name under
/// Polkadot's as its own, and runs none under a third TLD.
#[test]
fn a_stack_serves_its_own_tld_and_reads_the_reserved_one_as_it() {
	let chains = StackChains {
		relay: None,
		asset_hub: [0xc3; 32],
		people: [0xa1; 32],
		bulletin: [0xb2; 32],
	};
	let fork = Stack::new(
		identity(),
		"fork".into(),
		"fork".into(),
		chains,
		Vec::new(),
		&ReservedValuesPolicy::default(),
	)
	.expect("fork starts");
	let served =
		|product_id: &str| fork.served_id(&ProductId::for_test(product_id)).ok().map(String::from);

	assert_eq!(
		["app.fork", "app.dot", "app.paseo", "app.testnet", "localhost:3000"].map(served),
		[
			Some("app.fork".to_string()),
			Some("app.fork".to_string()),
			None,
			None,
			Some("localhost:3000".to_string())
		]
	);
	assert_eq!(
		bundled(
			&test_descriptor("fork", [0xa1; 32], [0xb2; 32], [0xc3; 32]),
			&ReservedValuesPolicy::default()
		)
		.map(|stack| stack.tld().to_owned()),
		Ok("fork".to_owned())
	);
}

/// A trusted label skips every prompt, so it counts only under an id the
/// stack serves: `peopl.com` parses, and must still prompt. `peopl.dot` is no
/// id on a `paseo` stack, so nothing that reached the core under it is
/// trusted.
#[test]
fn a_trusted_label_is_trusted_only_under_an_id_the_stack_serves() {
	let trusted = |stack_tld, product_id| on(stack_tld).trusts(&ProductId::for_test(product_id));

	assert_eq!(
		[
			trusted("paseo", "peopl.paseo"),
			trusted("dot", "peopl.dot"),
			trusted("fork", "dim2.fork"),
			trusted("paseo", "peopl.dot"),
			trusted("paseo", "peopl.testnet"),
			trusted("paseo", "peopl.com"),
			trusted("paseo", "app.peopl.paseo"),
		],
		[true, true, true, false, false, false, false]
	);
}

/// A product name is written under Polkadot's TLD or the stack's own, and no
/// other network's.
#[test]
fn a_stack_accepts_the_reserved_tld_and_its_own() {
	for (stack_tld, tld, accepted) in [
		("dot", "dot", true),
		("dot", "paseo", false),
		("paseo", "dot", true),
		("paseo", "paseo", true),
		("paseo", "testnet", false),
	] {
		assert_eq!(on(stack_tld).accepts_tld(tld), accepted, "{tld} on a {stack_tld} stack");
	}
}

/// A stack's own registry resolves a `dot` name, so the product it names is
/// the stack's and gets the stack's id. Keys derive from the id: served as
/// `game.dot`, what a testnet registry publishes would hold the keys of
/// Polkadot's `game.dot`. Only a stack on `dot` serves a `dot` id, and it
/// reads no other TLD as its own.
#[test]
fn a_dot_name_is_served_under_the_stacks_own_tld() {
	let served = |stack_tld, product_id| {
		on(stack_tld).served_id(&ProductId::for_test(product_id)).ok().map(String::from)
	};

	assert_eq!(
		[
			served("paseo", "game.dot"),
			served("paseo", "worker.game.dot"),
			served("dot", "game.dot"),
			served("dot", "game.paseo"),
		],
		[
			Some("game.paseo".to_string()),
			Some("worker.game.paseo".to_string()),
			Some("game.dot".to_string()),
			None,
		]
	);
}

/// The id a `dot` name is served under is the one keys derive from, so the
/// name as written is not an id the stack serves. The refusal names the id
/// the stack serves the product under, which is what a host opens instead.
#[test]
fn only_ids_under_the_stacks_own_tld_are_served() {
	let refusal = |stack_tld, product_id| {
		on(stack_tld)
			.require_served(&ProductId::for_test(product_id))
			.err()
			.map(|unserved| unserved.to_string())
	};

	assert_eq!(
		[
			refusal("paseo", "game.paseo"),
			refusal("paseo", "localhost"),
			refusal("dot", "game.dot"),
			refusal("paseo", "game.dot"),
			refusal("paseo", "game.testnet"),
		],
		[
			None,
			None,
			None,
			Some(
				"the paseo stack serves no product under the id game.dot, which names its \
				 product game.paseo"
					.to_string()
			),
			Some("the paseo stack serves no product under the id game.testnet".to_string()),
		]
	);
}

/// A `dot` name that fits the id limit can pass it under a longer TLD. No
/// product id names it there, so the stack does not serve it.
#[test]
fn a_dot_name_too_long_under_the_stacks_tld_is_not_served() {
	let labels = ["a".repeat(63), "b".repeat(63), "c".repeat(63), "d".repeat(60)];
	let longest_under_dot = ProductId::for_test(&format!("{}.dot", labels.join(".")));

	assert_eq!(
		(
			longest_under_dot.as_str().len(),
			on("dot").served_id(&longest_under_dot).is_ok(),
			on("paseo").served_id(&longest_under_dot).is_ok(),
		),
		(crate::product_id::PRODUCT_ID_MAX_BYTES, true, false)
	);
}

/// Polkadot's values, the `dot` TLD or a Polkadot genesis hash under any role,
/// a role the core reads or one it never reads, start only in a build that
/// allows them.
#[test]
fn reserved_values_need_the_builds_permission() {
	let on_dot = test_descriptor("dot", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	let on_polkadot_asset_hub =
		test_descriptor("paseo", [0xa1; 32], [0xb2; 32], POLKADOT_ASSET_HUB);
	let polkadot_people_as_another_role = with_an_unread_role(POLKADOT_PEOPLE);

	assert_eq!(
		[&on_dot, &on_polkadot_asset_hub, &polkadot_people_as_another_role].map(|descriptor| {
			(
				bundled(descriptor, &ReservedValuesPolicy::default()).err(),
				bundled(descriptor, &ReservedValuesPolicy::ALLOWED).is_ok(),
			)
		}),
		[
			(Some(StackError::ReservedTld { tld: "dot".to_string() }), true),
			(Some(StackError::ReservedGenesis { genesis_hash: POLKADOT_ASSET_HUB }), true),
			(Some(StackError::ReservedGenesis { genesis_hash: POLKADOT_PEOPLE }), true),
		]
	);
}

/// A stack a Rust host resolves itself meets the same reserved-value rule.
#[test]
fn a_stack_from_parts_is_held_to_the_reserved_values() {
	let chains = StackChains {
		relay: None,
		asset_hub: [0xc3; 32],
		people: POLKADOT_PEOPLE,
		bulletin: [0xb2; 32],
	};

	assert_eq!(
		(
			Stack::new(
				identity(),
				"polkadot".into(),
				"paseo".into(),
				chains.clone(),
				Vec::new(),
				&ReservedValuesPolicy::default()
			)
			.err(),
			Stack::new(
				identity(),
				"polkadot".into(),
				"paseo".into(),
				chains,
				Vec::new(),
				&ReservedValuesPolicy::ALLOWED
			)
			.is_ok(),
		),
		(Some(StackError::ReservedGenesis { genesis_hash: POLKADOT_PEOPLE }), true)
	);
}

/// A build reserves the values of a network it ships so that no other stack
/// passes for it. They are held to the rule Polkadot's are.
#[test]
fn a_builds_extra_reserved_values_are_refused() {
	let on_extra_tld = test_descriptor("testnet", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	let on_extra_asset_hub = test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xe5; 32]);
	let extra_hash_as_another_role = with_an_unread_role([0xd4; 32]);

	assert_eq!(
		[&on_extra_tld, &on_extra_asset_hub, &extra_hash_as_another_role].map(|descriptor| {
			(
				bundled(descriptor, &ReservedValuesPolicy::default()).is_ok(),
				bundled(descriptor, &reserving_extras()).err(),
			)
		}),
		[
			(true, Some(StackError::ReservedTld { tld: "testnet".to_string() })),
			(true, Some(StackError::ReservedGenesis { genesis_hash: [0xe5; 32] })),
			(true, Some(StackError::ReservedGenesis { genesis_hash: [0xd4; 32] })),
		]
	);
}

/// A build can add to the core's reserved values and cannot replace them.
#[test]
fn a_builds_extra_reserved_values_leave_the_cores_in_force() {
	let on_dot = test_descriptor("dot", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	let on_polkadot_people = test_descriptor("paseo", POLKADOT_PEOPLE, [0xb2; 32], [0xc3; 32]);

	assert_eq!(
		[&on_dot, &on_polkadot_people].map(|descriptor| bundled(descriptor, &reserving_extras())),
		[
			Err(StackError::ReservedTld { tld: "dot".to_string() }),
			Err(StackError::ReservedGenesis { genesis_hash: POLKADOT_PEOPLE }),
		]
	);
}

/// A stack allowed reserved values may name any of them, so extra ones beside
/// `allowed` would reserve nothing. The build is told instead.
#[test]
fn allowed_reserved_values_with_extra_ones_are_refused() {
	let descriptor = test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	let chains = StackChains {
		relay: None,
		asset_hub: [0xc3; 32],
		people: [0xa1; 32],
		bulletin: [0xb2; 32],
	};
	let policies = [
		ReservedValuesPolicy {
			extra_tlds: vec!["testnet".to_string()],
			..ReservedValuesPolicy::ALLOWED
		},
		ReservedValuesPolicy {
			extra_genesis_hashes: vec![[0xe5; 32]],
			..ReservedValuesPolicy::ALLOWED
		},
	];

	assert_eq!(
		policies.map(|policy| {
			(
				bundled(&descriptor, &policy).err(),
				Stack::new(
					identity(),
					"paseo".into(),
					"paseo".into(),
					chains.clone(),
					Vec::new(),
					&policy,
				)
				.err(),
			)
		}),
		[(); 2]
			.map(|()| (Some(StackError::AllowedWithExtras), Some(StackError::AllowedWithExtras))),
	);
}

/// A reserved TLD is compared with a stack's as written, and a stack's TLD is
/// a DNS label other than `li` and `localhost`, so any other entry would
/// reserve nothing. The build is told instead.
#[test]
fn an_extra_tld_no_stack_can_have_is_refused() {
	let descriptor = test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	let entries = ["li", "localhost", ".testnet", "Testnet", "testnet ", ""];
	let reserving = |entry: &str| ReservedValuesPolicy {
		extra_tlds: vec!["testnet".to_string(), entry.to_string()],
		..ReservedValuesPolicy::default()
	};

	assert_eq!(
		entries.map(|entry| bundled(&descriptor, &reserving(entry))),
		entries.map(|entry| Err(StackError::UnsupportedReservedTld { tld: entry.to_string() })),
	);
}

/// The policy is the build's own and stays the same whatever stack it runs, so
/// a fault in it is reported even while the stack breaks a rule of its own.
#[test]
fn a_policy_fault_is_reported_before_the_stacks() {
	let policy = ReservedValuesPolicy {
		extra_tlds: vec!["li".to_string()],
		..ReservedValuesPolicy::ALLOWED
	};
	let on_li = test_descriptor("li", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	let (_, bytes) = sign_test_descriptor(&on_li);
	let zero_asset_hub =
		StackChains { relay: None, asset_hub: [0; 32], people: [0xa1; 32], bulletin: [0xb2; 32] };

	assert_eq!(
		[
			bundled(&on_li, &policy),
			Stack::bundled(&test_stack_pointer(None), &bytes, &policy),
			Stack::new(
				identity(),
				"paseo".into(),
				"li".into(),
				zero_asset_hub,
				Vec::new(),
				&policy
			),
		],
		[(); 3].map(|()| Err(StackError::AllowedWithExtras)),
	);
}

/// An all-zero hash names no chain. On Asset Hub the core would wait on a
/// chain no host can dial, and a stack without a Relay leaves the role out.
#[test]
fn an_all_zero_relay_or_asset_hub_is_refused() {
	let stack = |relay, asset_hub| {
		let chains = StackChains { relay, asset_hub, people: [0xa1; 32], bulletin: [0xb2; 32] };
		Stack::new(
			identity(),
			"paseo".into(),
			"paseo".into(),
			chains,
			Vec::new(),
			&ReservedValuesPolicy::ALLOWED,
		)
	};

	assert_eq!(
		[stack(Some([0; 32]), [0xc3; 32]), stack(None, [0; 32])],
		[ChainIdentifier::Relay, ChainIdentifier::AssetHub]
			.map(|chain| Err(StackError::ZeroGenesis { chain })),
	);
}

/// The id comes from the pointer's key and the generation from the
/// descriptor.
#[test]
fn a_bundled_stack_is_identified_by_its_key_and_its_descriptors_generation() {
	let descriptor = test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	let (link, _) = sign_test_descriptor(&descriptor);
	let stack = bundled(&descriptor, &ReservedValuesPolicy::default()).expect("stack is valid");

	assert_eq!(
		(stack.id(), stack.generation()),
		(
			Pointer::from_link(&link)
				.expect("test link is a stack link")
				.stack_id()
				.as_str(),
			descriptor["generation"].as_str().expect("test descriptor names a generation"),
		)
	);
}

/// Hosts share links on the gateway of the copy they read at launch, so a
/// newer copy that only moves the gateway is the same stack and needs no
/// restart.
#[test]
fn a_copy_that_only_moves_its_gateway_is_the_same_stack() {
	let with_gateway = |gateway: &str| {
		let mut descriptor = test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
		descriptor["services"] = serde_json::json!([{ "kind": "web-gateway", "urls": [gateway] }]);
		bundled(&descriptor, &ReservedValuesPolicy::default()).expect("stack is valid")
	};

	assert_eq!(with_gateway("https://paseo.li/"), with_gateway("https://paseo.example/"));
}

/// An empty id or generation names no stack and no run of its chains, so
/// either is refused.
#[test]
fn a_stack_without_an_id_or_a_generation_is_refused() {
	let chains = StackChains {
		relay: None,
		asset_hub: [0xc3; 32],
		people: [0xa1; 32],
		bulletin: [0xb2; 32],
	};
	let stack = |id: &str, generation: &str| {
		let identity = StackIdentity { id: id.to_string(), generation: generation.to_string() };
		Stack::new(
			identity,
			"paseo".into(),
			"paseo".into(),
			chains.clone(),
			Vec::new(),
			&ReservedValuesPolicy::default(),
		)
		.err()
	};

	assert_eq!(
		(stack("", "generation"), stack("stack", "")),
		(
			Some(StackError::EmptyIdentity { field: "id" }),
			Some(StackError::EmptyIdentity { field: "generation" }),
		)
	);
}

/// A stack in `generation` over `chains`.
fn stack_in_run(generation: &str, chains: StackChains) -> Stack {
	stack_with_id("stack", generation, chains)
}

/// [`stack_in_run`] for the stack with this `id`, such as a fork's.
fn stack_with_id(id: &str, generation: &str, chains: StackChains) -> Stack {
	let identity = StackIdentity { id: id.to_string(), generation: generation.to_string() };
	let policy = ReservedValuesPolicy::default();
	Stack::new(identity, "paseo".to_string(), "paseo".to_string(), chains, Vec::new(), &policy)
		.expect("stack is valid")
}

/// A stack built from bare chains has no name of its own, so a host shows its
/// id, which must be as safe to show as a descriptor's name. The id itself
/// stays as given, since it keys what the core stores.
#[test]
fn a_stack_without_a_descriptor_is_shown_by_its_cleaned_id() {
	let id = "my\u{202e}\nstack";
	let stack = stack_with_id(id, "g1", stamp_test_chains());

	assert_eq!((stack.name(), stack.id()), ("mystack", id));
}

/// The chains of the stamp tests.
fn stamp_test_chains() -> StackChains {
	StackChains { relay: None, asset_hub: [0xc3; 32], people: [0xa1; 32], bulletin: [0xb2; 32] }
}

/// What the core read from one run's chains names accounts and blocks another
/// run does not have, so a value is read back only in the run that stamped it.
/// The relay chain, which the core never reads, is not part of the run.
#[test]
fn a_stamped_value_is_read_back_in_its_own_run_only() {
	let chains = stamp_test_chains();
	let run = stack_in_run("g1", chains.clone()).run();
	let stamped = run.stamp(b"value");
	let read_in = |stack: Stack| stack.run().read_stamped(&stamped).map(<[u8]>::to_vec);
	let mut other_tag = stamped.clone();
	other_tag[0] = 1;

	assert_eq!(
		[
			read_in(stack_in_run("g1", chains.clone())),
			read_in(stack_in_run("g1", StackChains { relay: Some([0x01; 32]), ..chains.clone() })),
			read_in(stack_in_run("g2", chains.clone())),
			read_in(stack_in_run("g1", StackChains { asset_hub: [0xc4; 32], ..chains.clone() })),
			read_in(stack_in_run("g1", StackChains { people: [0xa2; 32], ..chains.clone() })),
			read_in(stack_in_run("g1", StackChains { bulletin: [0xb3; 32], ..chains.clone() })),
			read_in(stack_with_id("fork", "g1", chains)),
			run.read_stamped(&other_tag).map(<[u8]>::to_vec),
		],
		[Some(b"value".to_vec()), Some(b"value".to_vec()), None, None, None, None, None, None]
	);
}

/// A descriptor refresh the core takes while it runs, such as new RPC
/// endpoints, keeps the stack and so the run its stored values carry. One that
/// restarts the chains, by a new generation or a new genesis hash, waits for
/// the next start and is another run, so that start ignores what the old run
/// stored. A new display name keeps both: it changes nothing the core runs on,
/// so nobody has to restart the app for it.
#[test]
fn a_refresh_keeps_the_run_unless_it_restarts_the_chains() {
	let base = test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	let edited = |edit: fn(&mut serde_json::Value)| {
		let mut descriptor = base.clone();
		edit(&mut descriptor);
		bundled(&descriptor, &ReservedValuesPolicy::default()).expect("stack is valid")
	};
	let running = bundled(&base, &ReservedValuesPolicy::default()).expect("stack is valid");
	let republished = |descriptor: &mut serde_json::Value| {
		let sequence = descriptor["sequence"].as_u64().expect("the descriptor has a sequence");
		descriptor["sequence"] = (sequence + 1).into();
	};
	let refreshed = [
		edited(|descriptor| {
			descriptor["chains"][1]["rpc"] = serde_json::json!(["wss://other.test.invalid"]);
		}),
		edited(republished),
		edited(|descriptor| descriptor["name"] = "Renamed".into()),
		edited(|descriptor| descriptor["generation"] = "next".into()),
		edited(|descriptor| {
			descriptor["chains"][2]["genesisHash"] =
				format!("0x{}", hex::encode([0xa9; 32])).into();
		}),
	];

	assert_eq!(
		refreshed.map(|stack| (stack == running, stack.run() == running.run())),
		[(true, true), (true, true), (true, true), (false, false), (false, false)]
	);
}

/// Installation recovery reads the registry at the stack's address, so a stack
/// that names none, or names the all-zero address, leaves it off rather than
/// reading the wrong contract.
#[test]
fn the_account_data_store_comes_from_the_descriptor() {
	let account_data_store = |contracts: Option<serde_json::Value>| {
		let mut descriptor = test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
		if let Some(contracts) = contracts {
			descriptor["contracts"] = contracts;
		}
		bundled(&descriptor, &ReservedValuesPolicy::default())
			.expect("stack is valid")
			.account_data_store()
	};
	let named = |address: String| Some(serde_json::json!({ "accountDataStore": address }));
	let other_contract = serde_json::json!({ "other": format!("0x{}", "22".repeat(20)) });

	assert_eq!(account_data_store(named(format!("0x{}", "22".repeat(20)))), Some([0x22; 20]));
	assert_eq!(account_data_store(named(format!("0x{}", "00".repeat(20)))), None);
	assert_eq!(account_data_store(Some(other_contract)), None);
	assert_eq!(account_data_store(None), None);
}

/// The core refuses a HOP node of product media that the stack does not list,
/// so the stack keeps the nodes as its descriptor writes them, and keeps none
/// when the descriptor lists no `hop` service.
#[test]
fn the_hop_nodes_come_from_the_descriptor() {
	let hop_nodes = |services: serde_json::Value| {
		let mut descriptor = test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]);
		descriptor["services"] = services;
		bundled(&descriptor, &ReservedValuesPolicy::default())
			.expect("stack is valid")
			.hop_nodes()
			.to_vec()
	};
	let nodes = ["wss://hop-0.test.invalid", "wss://hop-1.test.invalid:8443"];
	let turn = serde_json::json!({ "kind": "turn", "urls": ["wss://turn.test.invalid"] });

	assert_eq!(
		hop_nodes(serde_json::json!([turn, { "kind": "hop", "urls": nodes }])),
		nodes.map(str::to_string)
	);
	assert_eq!(hop_nodes(serde_json::json!([turn])), Vec::<String>::new());
	assert_eq!(hop_nodes(serde_json::json!([])), Vec::<String>::new());
}

/// A stack built from parts, such as a test host's, has no descriptor to list
/// HOP nodes, so it lists exactly the ones its host gives when it is built,
/// and none when the host gives none.
#[test]
fn a_stack_from_parts_lists_the_hop_nodes_its_host_gives() {
	let chains = StackChains {
		relay: None,
		asset_hub: [0xc3; 32],
		people: [0xa1; 32],
		bulletin: [0xb2; 32],
	};
	let from_parts = |hop_nodes: Vec<String>| {
		Stack::new(
			identity(),
			"paseo".into(),
			"paseo".into(),
			chains.clone(),
			hop_nodes,
			&ReservedValuesPolicy::default(),
		)
		.expect("stack is valid")
	};
	let nodes = vec!["wss://hop-0.test.invalid".to_string()];

	assert_eq!(from_parts(Vec::new()).hop_nodes(), &[] as &[String]);
	assert_eq!(from_parts(nodes.clone()).hop_nodes(), nodes);
	assert_ne!(from_parts(nodes), from_parts(Vec::new()));
}

/// A local descriptor file has no pointer, so the tool that reads it names
/// the stack.
#[test]
fn a_local_descriptor_runs_under_the_id_its_tool_gives_it() {
	let descriptor: Descriptor =
		serde_json::from_value(test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]))
			.expect("test descriptor is valid");

	let stack = Stack::local(
		"file:/stacks/fork.json".to_string(),
		&descriptor,
		&ReservedValuesPolicy::default(),
	)
	.expect("the descriptor is a stack the core runs");

	assert_eq!(
		(stack.id(), stack.generation()),
		("file:/stacks/fork.json", descriptor.generation.as_str())
	);
}

/// A host that serves no relay offers products none, as a stack whose
/// descriptor names no relay would.
#[test]
fn a_stack_without_its_relay_names_none() {
	let descriptor: Descriptor =
		serde_json::from_value(test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]))
			.expect("test descriptor is valid");
	let stack = Stack::local(
		"file:/stacks/fork.json".to_string(),
		&descriptor,
		&ReservedValuesPolicy::default(),
	)
	.expect("the descriptor is a stack the core runs");

	assert_eq!(
		(stack.chains().relay.is_some(), stack.without_relay().chains().relay),
		(true, None)
	);
}

/// An imported stack never uses reserved values, whatever the build allows
/// its own stack, so a link cannot make a host treat someone's chains as
/// Polkadot. It is held to the build's extra values too, which no stack in
/// that build may name.
#[test]
fn an_imported_stack_never_runs_on_reserved_values() {
	let tld_refused = |descriptor: serde_json::Value, build: &ReservedValuesPolicy| {
		let (link, bytes) = sign_test_descriptor(&descriptor);
		let pointer = Pointer::from_link(&link).expect("test link is a stack link");
		Stack::bundled(&pointer, &bytes, &build.for_imports()).err()
	};

	assert_eq!(
		[
			tld_refused(
				test_descriptor("dot", [0xa1; 32], [0xb2; 32], [0xc3; 32]),
				&ReservedValuesPolicy::ALLOWED
			),
			tld_refused(
				test_descriptor("testnet", [0xa1; 32], [0xb2; 32], [0xc3; 32]),
				&reserving_extras()
			),
			tld_refused(
				test_descriptor("paseo", [0xa1; 32], [0xb2; 32], [0xc3; 32]),
				&reserving_extras()
			),
		],
		[
			Some(StackError::ReservedTld { tld: "dot".to_string() }),
			Some(StackError::ReservedTld { tld: "testnet".to_string() }),
			None,
		]
	);
}

/// A host names a directory after each imported stack, so the name has to be a
/// plain file name whatever the stack's id holds, such as the slashes and colon
/// of a URL. It must also stay the same across releases, or a host would lose
/// the data it kept for the stack. The CLI keeps the state of an imported stack
/// under this name too.
#[test]
fn a_stacks_storage_name_is_a_fixed_file_name_for_any_id() {
	assert_eq!(
		[stack_storage_name("https://stack.test.invalid/stack.json"), stack_storage_name("abc")],
		[
			"stack-f3c80d5bebf0a4095681a31ceee4947e".to_string(),
			"stack-ba7816bf8f01cfea414140de5dae2223".to_string(),
		]
	);
}
