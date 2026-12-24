//! Compile-time check that the `Platform` super-trait composes its capability
//! traits with `Send + Sync + 'static` bounds and remains object-safe via
//! `async_trait`.

use truapi::platform::{
	ExecutableKind, HostIdentity, HostInfo, PairingHostConfig, Platform, PlatformInfo,
	ProductContext, ProductId, ProductIdError, ProductStorageKey, ProductStorageScope,
	RuntimeConfigValidationError, UnservedProduct,
};

fn _assert_platform_bounds<T: Platform + Send + Sync + 'static>() {}

fn _assert_platform_object_safe(_: &(dyn Platform + 'static)) {}

#[test]
fn runtime_config_validation_cases() {
	struct TestCase {
		name: &'static str,
		host_name: &'static str,
		host_icon: Option<&'static str>,
		expected: Result<(), RuntimeConfigValidationError>,
	}

	let cases = vec![
		TestCase {
			name: "accepts HTTPS host icon",
			host_name: "Polkadot Web",
			host_icon: Some("https://dot.li/dotli.png"),
			expected: Ok(()),
		},
		TestCase {
			name: "rejects empty host name",
			host_name: " ",
			host_icon: Some("https://dot.li/dotli.png"),
			expected: Err(RuntimeConfigValidationError::EmptyField { field: "host_info.name" }),
		},
		TestCase {
			name: "rejects relative host icon",
			host_name: "Polkadot Web",
			host_icon: Some("/dotli.png"),
			expected: Err(RuntimeConfigValidationError::InvalidHostIcon {
				source: url::ParseError::RelativeUrlWithoutBase,
			}),
		},
		TestCase {
			name: "rejects non-HTTPS host icon",
			host_name: "Polkadot Web",
			host_icon: Some("http://localhost:3000/dotli.png"),
			expected: Err(RuntimeConfigValidationError::InsecureHostIcon {
				scheme: "http".to_string(),
			}),
		},
	];

	for case in cases {
		let result = HostIdentity::new(
			HostInfo {
				name: case.host_name.to_string(),
				icon: case.host_icon.map(str::to_string),
				version: None,
				platform: truapi::latest::HostPlatform::Web,
			},
			PlatformInfo::default(),
		)
		.map(|_| ());
		assert_eq!(result, case.expected, "{}", case.name);
	}
}

#[test]
fn pairing_config_validation_cases() {
	struct TestCase {
		name: &'static str,
		host_name: &'static str,
		host_icon: Option<&'static str>,
		pairing_deeplink_scheme: &'static str,
		expected: Result<(), RuntimeConfigValidationError>,
	}

	let cases = vec![TestCase {
		name: "rejects malformed deeplink scheme",
		host_name: "Polkadot Web",
		host_icon: Some("https://dot.li/dotli.png"),
		pairing_deeplink_scheme: "polkadotapp://",
		expected: Err(RuntimeConfigValidationError::InvalidDeeplinkScheme {
			scheme: "polkadotapp://".to_string(),
		}),
	}];

	for case in cases {
		let result = PairingHostConfig::new(
			HostInfo {
				name: case.host_name.to_string(),
				icon: case.host_icon.map(str::to_string),
				version: None,
				platform: truapi::latest::HostPlatform::Web,
			},
			PlatformInfo::default(),
			truapi::platform::mock::mock_stack([0xa2; 32], [0xbb; 32], [0xcc; 32]),
			case.pairing_deeplink_scheme.to_string(),
		)
		.map(|_| ());
		assert_eq!(result, case.expected, "{}", case.name);
	}
}

#[test]
fn product_id_validation_cases() {
	for (raw, normalized) in [
		("Dotli.DOT", "dotli.dot"),
		(" localhost:3000 ", "localhost:3000"),
		("localhost", "localhost"),
		("dotli.dot", "dotli.dot"),
		("Host-Playground44.PASEO", "host-playground44.paseo"),
		("Browse.TESTNET", "browse.testnet"),
	] {
		assert_eq!(
			raw.parse::<ProductId>().map(String::from),
			Ok(normalized.to_string()),
			"{raw:?}"
		);
	}
	for malformed in ["example", "localhost.dot", "my_app.dot"] {
		assert_eq!(
			malformed.parse::<ProductId>(),
			Err(ProductIdError::Invalid { input: malformed.to_string() }),
			"{malformed} must not be accepted as a product identifier"
		);
	}
	assert_eq!(" ".parse::<ProductId>(), Err(ProductIdError::Empty));
}

/// A web domain parses, because any DNS label is a valid TLD. The host runs
/// a product only under an id its stack serves. A name under `dot` is not one
/// on a `paseo` stack, and the refusal says which id to open instead.
#[test]
fn a_host_runs_only_products_its_stack_serves() {
	let stack = truapi::platform::mock::mock_stack([0xa2; 32], [0xbb; 32], [0xcc; 32]);
	let run = |raw: &str| {
		let product_id: ProductId = raw.parse().expect("the id is well formed");
		ProductContext::served_by(&stack, product_id.clone(), ExecutableKind::App)
			.map(|product| product.product_id)
			.map_err(|error| (error, product_id))
	};

	for served in ["host-playground44.paseo", "localhost:3000"] {
		assert_eq!(run(served).map(String::from), Ok(served.to_string()));
	}
	for (unserved, served_as) in [
		("example.com", None),
		("browse.testnet", None),
		("dotli.dotty", None),
		("dotli.dot", Some("dotli.paseo")),
	] {
		let (error, product_id) = run(unserved).expect_err("the stack serves paseo only");
		let served_as = served_as.map(ProductId::for_test);
		assert_eq!(
			error,
			UnservedProduct { product_id, stack_tld: "paseo".to_string(), served_as }.into()
		);
	}
}

#[test]
fn the_owner_of_a_product_storage_key_is_found_whatever_the_id_and_key_hold() {
	// A product id can hold colons and so can a key, so the owner cannot be
	// found by searching for the next separator alone.
	for scope in [ProductStorageScope::Anonymous, ProductStorageScope::Account([0xab; 32])] {
		let key = ProductStorageKey::new(ProductId::for_test("localhost:3000"), scope, "a:b");
		assert_eq!(
			ProductStorageKey::owner_of(&key.encode()),
			Some(ProductId::for_test("localhost:3000")),
			"{scope}"
		);
	}
}

#[test]
fn a_product_storage_key_names_its_product_and_wallet_in_the_clear() {
	// Hosts store these strings and route reads by them, so the format is an
	// ABI: a change here breaks every host that decodes it.
	let wallet = ProductStorageKey::new(
		ProductId::for_test("Test.DOT"),
		ProductStorageScope::Account([0xab; 32]),
		"theme",
	);
	let signed_out = ProductStorageKey::new(
		ProductId::for_test("test.dot"),
		ProductStorageScope::Anonymous,
		"theme",
	);

	assert_eq!(
		[wallet.encode(), signed_out.encode()],
		[
			format!("truapi:product-storage:v2:8:test.dot:{}:theme", "ab".repeat(32)),
			"truapi:product-storage:v2:8:test.dot:anonymous:theme".to_string(),
		]
	);
}

#[test]
fn the_owner_of_an_unscoped_key_is_found() {
	// The core reads and clears those keys while it moves them, and a host
	// that keeps a store per product routes those calls by this owner.
	let product_id = ProductId::for_test("test.dot");
	let unscoped = format!("{}theme", ProductStorageKey::unscoped_owner_prefix(&product_id));
	let scoped =
		ProductStorageKey::new(product_id.clone(), ProductStorageScope::Anonymous, "theme")
			.encode();

	assert_eq!(unscoped, "truapi:product-storage:v1:8:test.dot:theme");
	assert_eq!(
		[unscoped.as_str(), scoped.as_str(), "unknown:key"].map(ProductStorageKey::owner_of),
		[Some(product_id.clone()), Some(product_id), None]
	);
}

#[test]
fn a_malformed_key_names_no_owner() {
	// A host that keeps a store per product routes a read by this owner, so a
	// key whose owner is not exactly one valid product id must name none.
	let malformed = [
		"truapi:product-storage:v2:7:caf\u{e9}.p:anonymous:k",
		"truapi:product-storage:v2:13:counter.paseo",
		"truapi:product-storage:v2:12:counter.paseo:anonymous:k",
		"truapi:product-storage:v2:99:counter.paseo:anonymous:k",
		"truapi:product-storage:v2:x:counter.paseo:anonymous:k",
		"truapi:product-storage:v2:4:caf\u{e9}.p:anonymous:k",
		"truapi:product-storage:v3:13:counter.paseo:anonymous:k",
		"k",
	];

	assert_eq!(malformed.map(ProductStorageKey::owner_of), [const { None }; 8]);
}

#[test]
fn chat_icons_accept_only_https_and_inline_images() {
	for hostile in [
		"javascript:alert(1)",
		"\u{0}javascript:alert(1)",
		"java\u{9}script:alert(1)",
		"JavaScript:alert(1)",
		"vbscript:msgbox(1)",
		"file:///etc/passwd",
		"fi\u{9}le:///etc/passwd",
		"data:text/html,<script>alert(1)</script>",
		"data: text/html,<script>alert(1)</script>",
		"data:\ttext/html;base64,AAAA",
		"data: TEXT/HTML;base64,AAAA",
		"data:image/svg+xml,<svg onload=alert(1)>",
		"blob:https://evil.example/x",
		"about:blank",
		"intent://evil#Intent;scheme=http;end",
		"content://com.evil/x",
		"//evil.example/x.png",
		"../../../etc/passwd",
		"http://tracker.example/pixel.png",
		"ftp://example.invalid/x.png",
	] {
		assert!(
			truapi::platform::validate_chat_icon("icon", hostile).is_err(),
			"{hostile:?} must be rejected"
		);
	}

	for allowed in [
		"",
		"   ",
		"https://example.invalid/icon.png",
		"data:image/png;base64,iVBORw0KGgo=",
		"data:image/jpeg;base64,/9j/4AAQ",
		"data:image/gif;base64,R0lGODlh",
		"data:image/webp;base64,UklGRg==",
		"data:image/avif;base64,AAAAGGZ0",
	] {
		assert!(
			truapi::platform::validate_chat_icon("icon", allowed).is_ok(),
			"{allowed:?} must be accepted"
		);
	}
}

#[test]
fn chat_names_keep_joiners_and_bidi_marks_but_drop_spoofing_controls() {
	for legitimate in ["👩‍💻 Devs", "👨‍👩‍👧 Family", "🏳️‍🌈 Pride", "می‌روم", "\u{200e}שלום", "🎲 Dice", ""]
	{
		assert!(
			truapi::platform::validate_chat_name("name", legitimate).is_ok(),
			"{legitimate:?} must be accepted"
		);
	}

	for spoofing in [
		"a\u{202e}b",
		"a\u{2066}b",
		"a\u{200b}b",
		"a\u{061c}b",
		"a\u{e0041}b",
		"a\u{feff}b",
		"a\u{0}b",
	] {
		assert!(
			truapi::platform::validate_chat_name("name", spoofing).is_err(),
			"{spoofing:?} must be rejected"
		);
	}
}

#[test]
fn chat_identifiers_normalize_and_bound_the_value_the_host_receives() {
	let nfc = truapi::platform::normalize_chat_identifier("botId", "cafe\u{301}").unwrap();
	assert_eq!(nfc, truapi::platform::normalize_chat_identifier("botId", "caf\u{e9}").unwrap());

	assert!(truapi::platform::normalize_chat_identifier("botId", "").is_err());
	assert!(truapi::platform::normalize_chat_identifier("botId", "   ").is_err());

	// The cap applies after NFC, which can expand the input.
	let expanding = "\u{1d160}".repeat(64);
	assert!(expanding.len() <= truapi::platform::CHAT_FIELD_MAX_BYTES);
	let rejected = truapi::platform::normalize_chat_identifier("botId", &expanding);
	assert!(rejected.is_err(), "a value that expands past the cap under NFC must be rejected");

	let oversized = "f".repeat(truapi::platform::CHAT_FIELD_MAX_BYTES + 1);
	assert!(truapi::platform::normalize_chat_identifier("botId", &oversized).is_err());

	let icon = "d".repeat(truapi::platform::CHAT_ICON_MAX_BYTES + 1);
	assert!(truapi::platform::validate_chat_icon("icon", &icon).is_err());
}

#[test]
fn chat_identifiers_reject_invisibles_that_names_keep() {
	// Every one of these renders identically to its plain spelling.
	for invisible in [
		"flip\u{200d}per",
		"flip\u{200c}per",
		"flip\u{fe0e}per",
		"flip\u{00ad}per",
		"flip\u{2060}per",
		"flip\u{205f}per",
		"flip\u{00a0}per",
	] {
		assert!(
			truapi::platform::normalize_chat_identifier("botId", invisible).is_err(),
			"{invisible:?} must not be a valid identifier"
		);
		// A display name still accepts them: emoji and Persian need joiners.
		assert!(
			truapi::platform::validate_chat_name("name", invisible).is_ok(),
			"{invisible:?} must remain a valid display name"
		);
	}

	// Ordinary identifiers, including an interior ASCII space, still pass.
	for ordinary in ["flipper", "flip-per", "flip per", "café", "支付"] {
		assert!(
			truapi::platform::normalize_chat_identifier("botId", ordinary).is_ok(),
			"{ordinary:?} must remain a valid identifier"
		);
	}
}
