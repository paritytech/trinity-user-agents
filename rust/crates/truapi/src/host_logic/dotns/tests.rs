use super::*;

/// The stack TLD the cases run on unless they name another. It is not `dot`,
/// so a `dot` name in a case is handed over under `paseo`.
const STACK_TLD: &str = "paseo";

/// A stack on `tld`.
fn stack(tld: &str) -> crate::stack::Stack {
	crate::test_support::test_stack(tld, [0xa1; 32], [0xb2; 32], [0xc3; 32])
}

/// A stack on `tld` whose products are shared on `gateway`, as a bundled
/// descriptor names it.
fn gateway_stack(tld: &str, gateway: &str) -> Stack {
	let mut descriptor =
		crate::test_support::test_descriptor(tld, [0xa1; 32], [0xb2; 32], [0xc3; 32]);
	descriptor["services"] = serde_json::json!([{ "kind": "web-gateway", "urls": [gateway] }]);
	let descriptor: trinity_stack::Descriptor =
		serde_json::from_value(descriptor).expect("the test descriptor is valid");
	let allowed = crate::platform::ReservedValuesPolicy::ALLOWED;
	Stack::local("test".to_owned(), &descriptor, &allowed).expect("the test stack is valid")
}

fn navigate(input: &str) -> NavigateDecision {
	parse_navigate(input, &stack(STACK_TLD))
}

#[test]
fn product_links_require_the_explicit_network_for_direct_and_share_forms() {
	let suffixes = ["dot", "paseo", "fork"];
	for suffix in suffixes {
		for mirror in ["", ".li"] {
			let input = format!("https://app.arena.coinflip.{suffix}{mirror}/play?mode=1#turn");
			assert_eq!(
				ProductLink::parse(&input, suffix),
				Some(ProductLink {
					identifier: ProductId::for_test(&format!("app.arena.coinflip.{suffix}")),
					path: "/play?mode=1#turn".to_string(),
					canonical_url: format!("https://app.arena.coinflip.{suffix}/play?mode=1#turn"),
				})
			);
			for other in suffixes.into_iter().filter(|other| *other != suffix) {
				assert_eq!(ProductLink::parse(&input, other), None);
			}
		}
	}
}

#[test]
fn product_links_normalize_supported_url_forms_and_preserve_routes() {
	for (input, path) in [
		("browse.dot", "/"),
		("https://browse.dot/", "/"),
		("polkadot://browse.dot", "/"),
		("polkadotapp://browse.dot/onboarding?ref=abc#intro", "/onboarding?ref=abc#intro"),
		("browse.dot.li/#/onboarding", "/#/onboarding"),
		("browse.dot/onboarding?ref=abc", "/onboarding?ref=abc"),
		("http://browse.dot.li?q=1#fragment", "/?q=1#fragment"),
		(" HTTP://BROWSE.DOT.LI./a%20b?q=x%2Fy#frag ", "/a%20b?q=x%2Fy#frag"),
	] {
		assert_eq!(
			ProductLink::parse(input, "dot"),
			Some(ProductLink {
				identifier: ProductId::for_test("browse.dot"),
				path: path.to_string(),
				canonical_url: format!("https://browse.dot{path}"),
			}),
			"{input}"
		);
	}
}

#[test]
fn product_links_reject_non_product_authorities() {
	for input in [
		"",
		"browse.test.li",
		"browse.com",
		"localhost:3000",
		"localhost.dot.li",
		"https://browse.dot:8443/path",
		"https://user@browse.dot.li/path",
		"javascript://browse.dot",
		"file://browse.dot",
		"otherwallet://browse.dot",
		"polkadotapp://pocket",
		"https://invalid_name.dot.li",
		"https://browse.dot.li..",
		"https://dot.li",
		"https://stg.revx.dev/editor?mod=other.dot",
	] {
		assert_eq!(ProductLink::parse(input, "dot"), None, "{input}");
	}
}

/// Hosts claim the share host, so it is the gateway's own host, whatever the
/// stack's TLD, and a stack with no gateway has none.
#[test]
fn the_share_host_is_the_gateway_host() {
	for (stack, expected) in [
		(gateway_stack("paseo", "https://paseo.li/"), Some("paseo.li")),
		(gateway_stack("testnet", "https://testnet.li/?network=previewnet"), Some("testnet.li")),
		(gateway_stack("dot", "https://dev-dot.li/"), Some("dev-dot.li")),
		(stack("paseo"), None),
	] {
		assert_eq!(product_share_host(&stack).as_deref(), expected, "{:?}", stack.web_gateway());
	}
}

/// A shared link opens on the gateway of the network it was shared on, so a
/// name of several labels goes in the path, which the gateway's certificate
/// covers, and the product is named by the id the stack serves it under.
#[test]
fn a_share_url_is_on_the_stack_gateway() {
	let dot = gateway_stack("dot", "https://dot.li/");
	let paseo = gateway_stack("paseo", "https://paseo.li/");
	let previewnet = gateway_stack("testnet", "https://testnet.li/?network=previewnet");
	for (stack, product, expected) in [
		(&dot, "browse.dot", Some("https://browse.dot.li/")),
		(&dot, "app.dim2.dot", Some("https://dot.li/app.dim2")),
		(&dot, "browse.paseo", None),
		(&dot, "localhost:3000", None),
		(&dot, "xn--a.dot", None),
		(&paseo, "browse.dot", Some("https://browse.paseo.li/")),
		(&previewnet, "browse.testnet", Some("https://browse.testnet.li/?network=previewnet")),
		(&stack("dot"), "browse.dot", None),
	] {
		let product = ProductId::for_test(product);
		let url = product_share_url(stack, &product);
		assert_eq!(url.as_deref(), expected, "{product}");
		if let Some(url) = url {
			let opened = ProductLink::parse_served(&url, stack).map(|link| link.identifier);
			assert_eq!(opened, stack.served_id(&product).ok(), "{url} opens what was shared");
		}
	}
}

/// A name on a network whose TLD is the share suffix is that network's
/// product, not a share link to a name one label shorter.
#[test]
fn a_network_on_the_share_suffix_keeps_its_own_names() {
	assert_eq!(
		ProductLink::parse("https://app.arena.li/play", "li").map(|link| link.identifier),
		Some(ProductId::for_test("app.arena.li"))
	);
}

/// A fork reads a name under `dot` or its own TLD as its own product, which
/// it hands over under its own TLD, and treats names under any other TLD as
/// web addresses.
#[test]
fn a_host_reads_only_its_own_and_the_reserved_tld_as_dotns() {
	for (input, stack_tld, served_as) in [
		("browse.fork", "fork", Some("browse.fork")),
		("browse.dot", "fork", Some("browse.fork")),
		("browse.paseo", "fork", None),
		("browse.testnet", "paseo", None),
		("browse.dot", "paseo", Some("browse.paseo")),
		("browse.dot", "dot", Some("browse.dot")),
		("browse.paseo", "dot", None),
	] {
		let expected = match served_as {
			Some(served) => NavigateDecision::DotName {
				identifier: ProductId::for_test(served),
				path: String::new(),
				canonical_url: format!("polkadot://{served}"),
			},
			None => NavigateDecision::External { url: format!("https://{input}/") },
		};
		assert_eq!(
			parse_navigate(input, &stack(stack_tld)),
			expected,
			"{input} on a {stack_tld} stack"
		);
	}
}

/// A link names the product a host opens by the id its stack serves it under,
/// as navigation does. A share link is read only on the stack's own gateway:
/// one shared on another network names a product of that network, which may
/// not be the one this stack serves under the same name.
#[test]
fn a_product_link_names_the_product_the_stack_serves() {
	let dot = gateway_stack("dot", "https://dot.li/");
	let fork = gateway_stack("fork", "https://fork.li/");
	let devnet = gateway_stack("dot", "https://dev-dot.li/");
	let previewnet = gateway_stack("testnet", "https://testnet.li/?network=previewnet");
	for (input, stack, served_as) in [
		("https://game.fork.li/play?x=1", &fork, Some("game.fork")),
		("https://game.dot.li/play?x=1", &fork, None),
		("game.dot/play?x=1", &fork, Some("game.fork")),
		("https://game.dot.li/play?x=1", &dot, Some("game.dot")),
		("https://dot.li/app.dim2/play?x=1", &dot, Some("app.dim2.dot")),
		("https://dot.li/browse.dot/play?x=1", &dot, Some("browse.dot")),
		("http://dot.li/app.dim2/play?x=1", &dot, Some("app.dim2.dot")),
		("dot.li/app.dim2/play?x=1", &dot, Some("app.dim2.dot")),
		("https://dot.li/pay?x=1", &dot, None),
		("https://game.paseo.li/play?x=1", &dot, None),
		("https://game.dev-dot.li/play?x=1", &devnet, Some("game.dot")),
		("https://game.dot.li/play?x=1", &devnet, None),
		("https://game.testnet.li/play?network=previewnet&x=1", &previewnet, Some("game.testnet")),
		("https://game.testnet.li/play?x=1", &previewnet, None),
		("https://game.fork.li/play?x=1", &stack("fork"), None),
	] {
		let expected = served_as.map(|served| ProductLink {
			identifier: ProductId::for_test(served),
			path: "/play?x=1".to_string(),
			canonical_url: format!("https://{served}/play?x=1"),
		});
		assert_eq!(
			ProductLink::parse_served(input, stack),
			expected,
			"{input} on {:?}",
			stack.web_gateway()
		);
	}
}

/// A Pocket deeplink always belongs to the host, so one for a product the
/// stack does not serve is refused, not opened as a web link. The card is
/// the served product's: a `dot` name on a fork names the fork's product.
#[test]
fn a_pocket_deeplink_names_a_product_the_stack_serves() {
	let link = |product: &str| format!("polkadotapp://pocket/add?product={product}&card=loyalty");
	for (product, stack_tld, served_as) in [
		("game.fork", "fork", Some("game.fork")),
		("game.dot", "fork", Some("game.fork")),
		("game.paseo", "fork", None),
		("game.testnet", "paseo", None),
	] {
		let decision = parse_navigate(&link(product), &stack(stack_tld));
		let named = match &decision {
			NavigateDecision::Pocket { identifier, canonical_url, .. } => {
				assert_eq!(canonical_url, &link(identifier.as_str()));
				Some(identifier.as_str())
			},
			NavigateDecision::Reject { .. } => None,
			other => panic!("{product} on a {stack_tld} stack: {other:?}"),
		};
		assert_eq!(named, served_as, "{product} on a {stack_tld} stack");
	}
}

enum Expected {
	Decision(NavigateDecision),
	Reject,
}

struct TestCase {
	name: &'static str,
	input: &'static str,
	expected: Expected,
}

fn dot(identifier: &str, path: &str) -> Expected {
	Expected::Decision(NavigateDecision::DotName {
		identifier: ProductId::for_test(identifier),
		path: path.to_string(),
		canonical_url: join_url("polkadot", identifier, path),
	})
}

/// Only for card ids that need no percent-encoding;
/// `pocket_canonical_url_reencodes_the_card_id` covers the ones that do.
fn pocket(identifier: &str, action: PocketDeeplinkAction, card_id: &str) -> Expected {
	let verb = match action {
		PocketDeeplinkAction::Add => "add",
		PocketDeeplinkAction::Open => "open",
	};
	Expected::Decision(NavigateDecision::Pocket {
		identifier: ProductId::for_test(identifier),
		action,
		card_id: card_id.to_string(),
		page_query: String::new(),
		canonical_url: format!("polkadotapp://pocket/{verb}?product={identifier}&card={card_id}"),
	})
}

fn pocket_collection() -> Expected {
	Expected::Decision(NavigateDecision::PocketCollection {
		canonical_url: "polkadotapp://pocket".to_string(),
	})
}

fn notification_settings() -> Expected {
	Expected::Decision(NavigateDecision::NotificationSettings)
}

fn localhost(host: &str, path: &str) -> Expected {
	Expected::Decision(NavigateDecision::Localhost {
		host: ProductId::for_test(host),
		path: path.to_string(),
		canonical_url: join_url("http", host, path),
	})
}

fn external(url: &str) -> Expected {
	Expected::Decision(NavigateDecision::External { url: url.to_string() })
}

/// Pinned as literals so the expectation does not borrow the production
/// builder it checks.
#[test]
fn product_destinations_require_canonical_product_identifiers() {
	for input in ["polkadot://invalid_name.dot", "localhost.dot", "-invalid.dot"] {
		std::assert_matches!(navigate(input), NavigateDecision::Reject { .. }, "{input}");
	}
}

#[test]
fn a_product_destination_is_handed_over_as_a_polkadot_url() {
	for (input, expected) in [
		("calculator.paseo", "polkadot://calculator.paseo"),
		("polkadot://calculator.paseo", "polkadot://calculator.paseo"),
		("https://calculator.paseo", "polkadot://calculator.paseo"),
		("calculator.paseo/deep/path?q=1#frag", "polkadot://calculator.paseo/deep/path?q=1#frag"),
		("MyTestApp.DOT", "polkadot://mytestapp.paseo"),
	] {
		let NavigateDecision::DotName { canonical_url, .. } = navigate(input) else {
			panic!("{input} should classify as a dotNS product destination");
		};
		assert_eq!(canonical_url, expected, "for {input}");
	}
}

/// A web address keeps its scheme, so the two stay distinguishable.
#[test]
fn a_web_address_is_still_handed_over_as_https() {
	let NavigateDecision::External { url } = navigate("https://example.com/x") else {
		panic!("example.com should classify as external");
	};
	assert_eq!(url, "https://example.com/x");
}

#[test]
fn parse_navigate_cases() {
	let cases = vec![
		TestCase { name: "dot bare", input: "mytestapp.dot", expected: dot("mytestapp.paseo", "") },
		TestCase {
			name: "dot trailing root dot",
			input: "example.dot.",
			expected: dot("example.paseo", ""),
		},
		TestCase {
			name: "dot trailing root dot with path",
			input: "https://example.dot./path",
			expected: dot("example.paseo", "path"),
		},
		TestCase {
			name: "dot li is external",
			input: "mytestapp.dot.li",
			expected: external("https://mytestapp.dot.li/"),
		},
		TestCase {
			name: "dot with https",
			input: "https://mytestapp.dot",
			expected: dot("mytestapp.paseo", ""),
		},
		TestCase {
			name: "dot with http",
			input: "http://mytestapp.dot",
			expected: dot("mytestapp.paseo", ""),
		},
		TestCase {
			name: "dot with path",
			input: "mytestapp.dot/some/path",
			expected: dot("mytestapp.paseo", "some/path"),
		},
		TestCase {
			name: "dot with query only",
			input: "pr508.faucet.dot?embed=1",
			expected: dot("pr508.faucet.paseo", "?embed=1"),
		},
		TestCase {
			name: "dot with hash only",
			input: "pr508.faucet.dot#section=main",
			expected: dot("pr508.faucet.paseo", "#section=main"),
		},
		TestCase {
			name: "dot with path query hash",
			input: "pr508.faucet.dot/nested/path?embed=1#frame=compact",
			expected: dot("pr508.faucet.paseo", "nested/path?embed=1#frame=compact"),
		},
		TestCase {
			name: "polkadot scheme dot host",
			input: "polkadot://currenthost.dot/mytestapp.dot",
			expected: dot("currenthost.paseo", "mytestapp.dot"),
		},
		TestCase {
			name: "pocket add deeplink",
			input: "polkadotapp://pocket/add?product=game.dot&card=loyalty",
			expected: pocket("game.paseo", PocketDeeplinkAction::Add, "loyalty"),
		},
		TestCase {
			name: "pocket open deeplink with mixed case and arguments in either order",
			input: "polkadotapp://Pocket/open?card=loyalty&product=Game.DOT",
			expected: pocket("game.paseo", PocketDeeplinkAction::Open, "loyalty"),
		},
		TestCase {
			name: "pocket deeplink without a card is rejected",
			input: "polkadotapp://pocket/add?product=game.dot",
			expected: Expected::Reject,
		},
		TestCase {
			name: "pocket deeplink without a product is rejected",
			input: "polkadotapp://pocket/add?card=loyalty",
			expected: Expected::Reject,
		},
		TestCase {
			name: "pocket deeplink naming a product outside dotNS is rejected",
			input: "polkadotapp://pocket/add?product=example.com&card=loyalty",
			expected: Expected::Reject,
		},
		TestCase {
			name: "pocket deeplink naming a localhost product is rejected",
			input: "polkadotapp://pocket/add?product=localhost:3000&card=loyalty",
			expected: Expected::Reject,
		},
		TestCase {
			name: "pocket deeplink without an action opens the collection",
			input: "polkadotapp://pocket",
			expected: pocket_collection(),
		},
		TestCase {
			name: "pocket collection deeplink takes no arguments",
			input: "polkadotapp://pocket/?product=game.dot&card=loyalty",
			expected: pocket_collection(),
		},
		TestCase {
			name: "a pocket action this core does not serve is rejected",
			input: "polkadotapp://pocket/frobnicate?product=game.dot&card=loyalty",
			expected: Expected::Reject,
		},
		TestCase {
			name: "pocket under a web scheme is an ordinary host",
			input: "https://pocket/add?product=game.dot&card=loyalty",
			expected: external("https://pocket/add?product=game.dot&card=loyalty"),
		},
		TestCase {
			name: "pocket under the product scheme is not the pocket",
			input: "polkadot://pocket/add?product=game.dot&card=loyalty",
			expected: Expected::Reject,
		},
		TestCase {
			name: "a product's own pocket path is an app route",
			input: "polkadot://game.dot/-/pocket/add?card=loyalty",
			expected: dot("game.paseo", "-/pocket/add?card=loyalty"),
		},
		TestCase {
			name: "notification settings deeplink opens the settings",
			input: "polkadotapp://settings/notifications",
			expected: notification_settings(),
		},
		TestCase {
			name: "notification settings deeplink with surrounding spaces opens the settings",
			input: "  polkadotapp://settings/notifications  ",
			expected: notification_settings(),
		},
		TestCase {
			name: "notification settings deeplink with a trailing slash is an app link",
			input: "polkadotapp://settings/notifications/",
			expected: external("polkadotapp://settings/notifications/"),
		},
		TestCase {
			name: "notification settings deeplink with an upper case scheme opens the settings",
			input: "POLKADOTAPP://settings/notifications",
			expected: notification_settings(),
		},
		TestCase {
			name: "notification settings deeplink with a tab inside opens the settings",
			input: "polkadotapp://settings/notifi\tcations",
			expected: notification_settings(),
		},
		TestCase {
			name: "notification settings deeplink with a dot segment opens the settings",
			input: "polkadotapp://settings/./notifications",
			expected: notification_settings(),
		},
		TestCase {
			name: "notification settings under another host case is an app link",
			input: "POLKADOTAPP://Settings/notifications",
			expected: external("polkadotapp://Settings/notifications"),
		},
		TestCase {
			name: "notification settings deeplink with an empty segment is an app link",
			input: "polkadotapp://settings//notifications",
			expected: external("polkadotapp://settings//notifications"),
		},
		TestCase {
			name: "settings deeplink without a page is an app link",
			input: "polkadotapp://settings",
			expected: external("polkadotapp://settings"),
		},
		TestCase {
			name: "another settings page is an app link",
			input: "polkadotapp://settings/other",
			expected: external("polkadotapp://settings/other"),
		},
		TestCase {
			name: "notification settings deeplink with a query is an app link",
			input: "polkadotapp://settings/notifications?from=card",
			expected: external("polkadotapp://settings/notifications?from=card"),
		},
		TestCase {
			name: "notification settings deeplink with a fragment is an app link",
			input: "polkadotapp://settings/notifications#top",
			expected: external("polkadotapp://settings/notifications#top"),
		},
		TestCase {
			name: "notification settings under a web scheme is an ordinary host",
			input: "https://settings/notifications",
			expected: external("https://settings/notifications"),
		},
		TestCase {
			name: "reject the iOS settings scheme",
			input: "app-settings:",
			expected: Expected::Reject,
		},
		TestCase {
			name: "reject the iOS notification settings scheme",
			input: "app-settings:notifications",
			expected: Expected::Reject,
		},
		TestCase {
			name: "polkadotapp scheme hands off to the app",
			input: "polkadotapp://pay",
			expected: external("polkadotapp://pay"),
		},
		TestCase {
			name: "polkadot scheme with path",
			input: "polkadot://currenthost.dot/mytestapp.dot/settings",
			expected: dot("currenthost.paseo", "mytestapp.dot/settings"),
		},
		TestCase {
			name: "polkadot scheme with query and hash",
			input: "polkadot://currenthost.dot/mytestapp.dot?embed=1#frame=compact",
			expected: dot("currenthost.paseo", "mytestapp.dot?embed=1#frame=compact"),
		},
		TestCase {
			name: "dot subdomain",
			input: "sub.acme.dot/path",
			expected: dot("sub.acme.paseo", "path"),
		},
		TestCase {
			name: "dot mixed case",
			input: "Example.DOT/Path",
			expected: dot("example.paseo", "Path"),
		},
		TestCase {
			name: "dot with port is rejected",
			input: "https://x.dot:8080/path",
			expected: Expected::Reject,
		},
		TestCase {
			name: "dot with userinfo is rejected",
			input: "https://user:pass@x.dot/path",
			expected: Expected::Reject,
		},
		TestCase {
			name: "paseo bare",
			input: "mytestapp.paseo",
			expected: dot("mytestapp.paseo", ""),
		},
		TestCase {
			name: "paseo with path query hash",
			input: "pr508.faucet.paseo/nested/path?embed=1#frame=compact",
			expected: dot("pr508.faucet.paseo", "nested/path?embed=1#frame=compact"),
		},
		TestCase {
			name: "paseo mixed case",
			input: "Example.PASEO/Path",
			expected: dot("example.paseo", "Path"),
		},
		TestCase {
			name: "polkadot scheme paseo host",
			input: "polkadot://currenthost.paseo/mytestapp.paseo",
			expected: dot("currenthost.paseo", "mytestapp.paseo"),
		},
		TestCase {
			name: "paseo with port is rejected",
			input: "https://x.paseo:8443/path",
			expected: Expected::Reject,
		},
		TestCase {
			name: "paseo with userinfo is rejected",
			input: "https://user:pass@x.paseo/path",
			expected: Expected::Reject,
		},
		TestCase {
			name: "trim whitespace",
			input: "  mytestapp.dot/path  ",
			expected: dot("mytestapp.paseo", "path"),
		},
		TestCase {
			name: "localhost bare with port",
			input: "localhost:3000",
			expected: localhost("localhost:3000", ""),
		},
		TestCase {
			name: "localhost with port and path",
			input: "localhost:3000/some/path",
			expected: localhost("localhost:3000", "some/path"),
		},
		TestCase {
			name: "localhost with explicit http",
			input: "http://localhost:5000",
			expected: localhost("localhost:5000", ""),
		},
		TestCase {
			name: "localhost with http and path",
			input: "http://localhost:5000/path",
			expected: localhost("localhost:5000", "path"),
		},
		TestCase {
			name: "localhost with query and hash",
			input: "localhost:3000/path?q=1#h",
			expected: localhost("localhost:3000", "path?q=1#h"),
		},
		TestCase {
			name: "localhost without port",
			input: "localhost",
			expected: localhost("localhost", ""),
		},
		TestCase {
			name: "localhost without port with path",
			input: "localhost/path",
			expected: localhost("localhost", "path"),
		},
		TestCase {
			name: "external bare domain",
			input: "google.com",
			expected: external("https://google.com/"),
		},
		TestCase {
			name: "external bare domain with path",
			input: "google.com/search?q=test",
			expected: external("https://google.com/search?q=test"),
		},
		TestCase {
			name: "external preserves https",
			input: "https://example.com/page",
			expected: external("https://example.com/page"),
		},
		TestCase {
			name: "external preserves http",
			input: "http://example.com/page",
			expected: external("http://example.com/page"),
		},
		TestCase {
			name: "external dot li",
			input: "acme.dot.li/path/1",
			expected: external("https://acme.dot.li/path/1"),
		},
		TestCase {
			name: "external messages handoff",
			input: "sms:+15551234567",
			expected: external("sms:+15551234567"),
		},
		TestCase {
			name: "external maps handoff",
			input: "maps:?q=Berlin",
			expected: external("maps:?q=Berlin"),
		},
		TestCase { name: "reject empty", input: "", expected: Expected::Reject },
		TestCase { name: "reject whitespace", input: "   ", expected: Expected::Reject },
		TestCase { name: "reject unparseable", input: ":::invalid", expected: Expected::Reject },
		TestCase {
			name: "reject javascript URI",
			input: "javascript:alert(1)",
			expected: Expected::Reject,
		},
		TestCase {
			name: "reject file URI",
			input: "file:///etc/passwd",
			expected: Expected::Reject,
		},
		TestCase {
			name: "reject data URI",
			input: "data:text/html,<script>alert(1)</script>",
			expected: Expected::Reject,
		},
		TestCase {
			name: "reject vbscript URI",
			input: "vbscript:msgbox(1)",
			expected: Expected::Reject,
		},
	];

	for case in cases {
		let actual = navigate(case.input);
		match case.expected {
			Expected::Decision(expected) => assert_eq!(actual, expected, "{}", case.name),
			Expected::Reject => {
				std::assert_matches!(
					actual,
					NavigateDecision::Reject { .. },
					"{}: expected Reject, got {actual:?}",
					case.name,
				)
			},
		}
	}

	let nfc = navigate("café.dot");
	let nfd = navigate("cafe\u{0301}.dot");
	match (&nfc, &nfd) {
		(
			NavigateDecision::DotName { identifier: a, .. },
			NavigateDecision::DotName { identifier: b, .. },
		) => assert_eq!(a, b, "NFC and NFD inputs must normalize to one identifier"),
		other => panic!("expected two DotName decisions, got {other:?}"),
	}
}

#[test]
fn pocket_deeplinks_screen_the_card_id_the_way_removal_does() {
	// A deeplink and `remove_card` name the same card, so they have to
	// agree on what the name is. Removal normalizes, so navigation does
	// too, or `?card=%20loyalty%20` adds a card that cannot be removed.
	match navigate("polkadotapp://pocket/add?product=game.dot&card=%20loyalty%20") {
		NavigateDecision::Pocket { card_id, canonical_url, .. } => {
			assert_eq!(card_id, "loyalty");
			assert_eq!(
				canonical_url, "polkadotapp://pocket/add?product=game.paseo&card=loyalty",
				"the canonical form carries the normalized id"
			);
		},
		other => panic!("expected a Pocket decision, got {other:?}"),
	}

	// NFD and NFC spellings of one name must not be two cards.
	let nfc = navigate("polkadotapp://pocket/open?product=game.dot&card=caf%C3%A9");
	let nfd = navigate("polkadotapp://pocket/open?product=game.dot&card=cafe%CC%81");
	match (&nfc, &nfd) {
		(
			NavigateDecision::Pocket { card_id: a, .. },
			NavigateDecision::Pocket { card_id: b, .. },
		) => assert_eq!(a, b, "NFC and NFD spellings name one card"),
		other => panic!("expected two Pocket decisions, got {other:?}"),
	}

	// The bounds chat applies to its own identifiers apply here too.
	let too_long = "a".repeat(257);
	for input in [
		format!("polkadotapp://pocket/add?product=game.dot&card={too_long}"),
		// A zero-width joiner lets two distinct ids render identically.
		"polkadotapp://pocket/add?product=game.dot&card=loy%E2%80%8Dalty".to_string(),
		"polkadotapp://pocket/add?product=game.dot&card=%20%20".to_string(),
		format!("polkadotapp://pocket/open?product=game.dot&card=a&v={}", "a".repeat(2048)),
		"polkadotapp://pocket/open?product=game.dot&card=a&v={x}".to_string(),
		"polkadotapp://pocket/open?product=game.dot&card=a&v=1%".to_string(),
		"polkadotapp://pocket/open?product=game.dot&card=a&v=%+1".to_string(),
	] {
		std::assert_matches!(
			navigate(&input),
			NavigateDecision::Reject { .. },
			"{input} should be refused"
		);
	}
}

#[test]
fn pocket_canonical_url_reencodes_the_card_id() {
	// `card` arrives percent-decoded, so a card id carrying URL syntax
	// would otherwise re-parse as a different deeplink: `#` starts a
	// fragment and `&` starts a second parameter. Page params stay as
	// written, and `add` loads no page, so it drops them.
	for (input, expected) in [
		(
			"polkadotapp://pocket/add?product=game.dot&card=a%23b&open=x",
			"polkadotapp://pocket/add?product=game.paseo&card=a%23b",
		),
		(
			"polkadotapp://pocket/open?product=game.dot&card=a%26open%3Dx",
			"polkadotapp://pocket/open?product=game.paseo&card=a%26open%3Dx",
		),
		(
			"polkadotapp://pocket/open?v=a+b%26c&card=x&product=game.dot&card=y&flag",
			"polkadotapp://pocket/open?product=game.paseo&card=x&v=a+b%26c&flag",
		),
	] {
		match navigate(input) {
			NavigateDecision::Pocket { canonical_url, card_id, .. } => {
				assert_eq!(canonical_url, expected, "canonical url for {input}");
				// Re-parsing the canonical form has to name the same card.
				match navigate(&canonical_url) {
					NavigateDecision::Pocket { card_id: again, .. } => {
						assert_eq!(again, card_id, "round trip for {input}")
					},
					other => panic!("canonical url stopped being a Pocket target: {other:?}"),
				}
			},
			other => panic!("expected a Pocket decision for {input}, got {other:?}"),
		}
	}
}
