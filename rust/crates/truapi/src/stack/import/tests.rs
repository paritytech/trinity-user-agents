use trinity_stack::Pointer;

use super::*;
use crate::test_support::{test_descriptor, test_descriptor_chain, test_stack_pointer};

/// A descriptor on `tld` whose People chain lists `people_rpc`.
fn descriptor_with(tld: &str, people_rpc: &str) -> Descriptor {
	let mut descriptor = test_descriptor(tld, [0xa1; 32], [0xbb; 32], [0xcc; 32]);
	let mut people = test_descriptor_chain("People", [0xa1; 32], Some(1004));
	people["rpc"] = serde_json::json!([people_rpc]);
	descriptor["chains"][2] = people;
	serde_json::from_value(descriptor).expect("test descriptor is valid")
}

/// The prompt is the person's only warning before a stack they cannot
/// judge runs, so each fact it states must follow from the one thing that
/// makes it true: no key in the link, a descriptor or chain reached without
/// TLS, or the TLD the build's own stack derives accounts under.
#[test]
fn the_prompt_states_each_risk_the_stack_carries() {
	let signed = test_stack_pointer(Some(&[0x11; 32]));
	let over_http =
		Pointer::new("http://192.168.1.5/stack.json", None).expect("a private address may be http");
	let tls = descriptor_with("testnet", "wss://people.test.invalid");
	let prompt = |pointer: &Pointer, descriptor: &Descriptor| {
		let StackImportPrompt { unsigned, local_unencrypted, shares_bundled_tld, .. } =
			StackImportPrompt::new(pointer, descriptor, "paseo");
		(unsigned, local_unencrypted, shares_bundled_tld)
	};

	assert_eq!(
		[
			prompt(&signed, &tls),
			prompt(&test_stack_pointer(None), &tls),
			prompt(&over_http, &tls),
			prompt(&signed, &descriptor_with("testnet", "WS://10.0.0.2:9944")),
			prompt(&signed, &descriptor_with("paseo", "wss://people.test.invalid")),
		],
		[
			(false, false, false),
			(true, false, false),
			(true, true, false),
			(false, true, false),
			(false, false, true),
		]
	);
}
