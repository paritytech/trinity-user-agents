//! Product identity parsing through the shared public entry point.

use truapi::ProductIdError;

#[test]
fn syntax_parsing_normalizes_identity_without_a_stack() {
	let inputs = [
		" PEOPL.DOT ",
		"worker.truapi-playground.paseo",
		"App.Arena.Coinflip.other",
		"localhost",
		" LOCALHOST:3000 ",
	];
	assert_eq!(
		inputs.map(|input| truapi::parse_product_id(input.to_string()).map(String::from)),
		[
			Ok("peopl.dot".to_string()),
			Ok("worker.truapi-playground.paseo".to_string()),
			Ok("app.arena.coinflip.other".to_string()),
			Ok("localhost".to_string()),
			Ok("localhost:3000".to_string()),
		]
	);
}

#[test]
fn invalid_identity_keeps_its_typed_rejection() {
	assert_eq!(truapi::parse_product_id(" \t\n ".to_string()), Err(ProductIdError::Empty));
	for input in ["not a product", " tést.dot ", "app/peopl.dot", "localhost:3000.dot", ".dot"] {
		assert_eq!(
			truapi::parse_product_id(input.to_string()),
			Err(ProductIdError::Invalid { input: input.to_string() })
		);
	}
}

#[test]
fn identity_length_is_checked_after_normalization_without_truncating() {
	let label = "a".repeat(63);
	let at_limit = format!("{label}.{label}.{label}.{}.a", "a".repeat(62));
	let over_limit = format!("{label}.{label}.{label}.{label}.a");
	assert_eq!(
		[
			truapi::parse_product_id(format!(" {at_limit} ")).map(String::from),
			truapi::parse_product_id(format!(" {over_limit} ")).map(String::from),
		],
		[
			Ok(at_limit),
			Err(ProductIdError::TooLong { limit: truapi::PRODUCT_ID_MAX_BYTES, actual: 257 }),
		]
	);
}
