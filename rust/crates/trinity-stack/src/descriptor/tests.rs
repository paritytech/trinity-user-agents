use super::*;

const RELAY: &str = r#"[{"role":"Relay","genesisHash":"0x860145753657e73c29b9388ffa0a8aebc643ea87434b4b271b6c3c3cc9e6bf92","rpc":["ws://127.0.0.1:9944"]}]"#;

#[test]
fn deserialising_directly_applies_the_same_rules() {
	let broken = format!(
		r#"{{"$v":1,"sequence":1,"generation":"g","id":"a","name":"A","network":"n","tld":".dot","services":[],"chains":{RELAY}}}"#
	);
	let error = serde_json::from_str::<Descriptor>(&broken).unwrap_err();
	assert!(error.to_string().starts_with("invalid-tld:"), "{error}");
	let valid: Descriptor = serde_json::from_str(&broken.replace(".dot", "dot")).unwrap();
	let round_trip: Descriptor =
		serde_json::from_str(&serde_json::to_string(&valid).unwrap()).unwrap();
	assert_eq!(round_trip, valid);
}

/// The parsed views return the bytes and service in the descriptor's strings, so a reader does
/// not decode the hex itself.
#[test]
fn test_parsed_views() {
	let document: serde_json::Value =
		serde_json::from_str(include_str!("../../vectors/documents/valid-dotns.json")).unwrap();
	let descriptor = Descriptor::from_json(document).unwrap();

	let people = descriptor.chain("People").unwrap();
	let mut genesis = [0; 32];
	hex::decode_to_slice(&people.genesis_hash[2..], &mut genesis).unwrap();
	assert_eq!(people.genesis(), genesis);

	let dub = descriptor.service("dub").unwrap();
	assert_eq!(dub.urls, ["https://previewnet.substrate.dev/dub/"]);
	assert_eq!(descriptor.service("web-gateway"), None);

	assert_eq!(descriptor.dotns_address("registrar"), Some([0xaa; 20]));
	assert_eq!(descriptor.dotns_address("popController"), None);

	assert_eq!(descriptor.contract_address("accountDataStore"), Some([0x22; 20]));
	assert_eq!(descriptor.contract_address("registrar"), None);
}

fn gateway(url: &str) -> WebGateway {
	let mut document: serde_json::Value =
		serde_json::from_str(include_str!("../../vectors/documents/valid-dotns.json")).unwrap();
	document["services"] = serde_json::json!([{ "kind": "web-gateway", "urls": [url] }]);
	Descriptor::from_json(document).unwrap().web_gateway().unwrap().unwrap()
}

fn page(name: &str, path: &str) -> Option<WebPage> {
	Some(WebPage { name: name.to_owned(), path: path.to_owned() })
}

/// A shared link opens the product it was shared for: every URL a gateway gives reads back as
/// its name, in both forms, with the gateway's path, port and query.
#[test]
fn a_gateway_reads_back_every_url_it_gives() {
	let gateways = [
		"https://testnet.li/",
		"https://testnet.li/?network=previewnet",
		"https://gateway.example/gw/?n=x",
		"http://localhost:5173/?network=previewnet",
	];
	for url in gateways {
		let gateway = gateway(url);
		for (name, full_name) in [
			("my-app", "my-app.testnet"),
			("my-app.testnet", "my-app.testnet"),
			("sub.my-app.testnet", "sub.my-app.testnet"),
			("a.b.c.testnet", "a.b.c.testnet"),
		] {
			let link = gateway.url(name).unwrap();
			assert_eq!(gateway.page(&link), page(full_name, "/"), "{link}");
		}
	}
}

/// The page a link names reaches the product, without the gateway's own query, which only picks
/// the stack.
#[test]
fn a_gateway_page_keeps_the_route_without_the_gateway_query() {
	let gateway = gateway("https://testnet.li/?network=previewnet");
	let cases = [
		(
			"https://testnet.li/sub.my-app/x/y?network=previewnet&q=1#top",
			"sub.my-app",
			"/x/y?q=1#top",
		),
		("https://my-app.testnet.li/x?q=1&network=previewnet", "my-app", "/x?q=1"),
		("https://testnet.li/sub.my-app/?network=previewnet", "sub.my-app", "/"),
	];
	for (link, name, path) in cases {
		assert_eq!(gateway.page(link), page(&format!("{name}.testnet"), path), "{link}");
	}
}

/// Only the two forms of this gateway name a product. The gateway's own pages, such as
/// `/pay`, stay the host's, and a link for another stack on the same gateway is refused.
#[test]
fn a_gateway_refuses_links_it_does_not_give() {
	let gateway = gateway("https://testnet.li/?network=previewnet");
	let refused = [
		"https://testnet.li/pay?network=previewnet",
		"https://testnet.li/?network=previewnet",
		"https://my-app.testnet.li/",
		"https://my-app.testnet.li/?network=other",
		"http://my-app.testnet.li/?network=previewnet",
		"https://my-app.testnet.li:8443/?network=previewnet",
		"https://user@my-app.testnet.li/?network=previewnet",
		"https://sub.my-app.testnet.li/?network=previewnet",
		"https://my-app.dot.li/?network=previewnet",
		"https://testnet.li/My-App.x?network=previewnet",
		"https://testnet.li/a..b?network=previewnet",
		"testnet.li/sub.my-app?network=previewnet",
	];
	for link in refused {
		assert_eq!(gateway.page(link), None, "{link}");
	}
	let nested = self::gateway("https://gateway.example/gw/?n=x");
	assert_eq!(nested.page("https://gateway.example/other/sub.my-app?n=x"), None);
}
