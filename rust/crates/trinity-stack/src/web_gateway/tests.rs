use super::*;

fn gateway(url: &str) -> WebGateway {
	let mut document: serde_json::Value =
		serde_json::from_str(include_str!("../../vectors/documents/valid-dotns.json")).unwrap();
	document["services"] = serde_json::json!([{ "kind": "web-gateway", "urls": [url] }]);
	Descriptor::from_json(document).unwrap().web_gateway().unwrap().unwrap()
}

fn parsed(link: &str) -> Url {
	Url::parse(link).expect("the test link is a URL")
}

fn page(name: &str, path: &str) -> Option<WebPage> {
	Some(WebPage { name: name.to_owned(), path: path.to_owned() })
}

/// A shared link opens the product it was shared for: the URL a gateway gives for a name reads
/// back as that name, in both forms, with the gateway's path, port and query.
#[test]
fn a_gateway_reads_back_the_urls_it_gives() {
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
			("09", "09.testnet"),
		] {
			let link = gateway.url(name).unwrap();
			assert_eq!(gateway.page(&parsed(&link)), page(full_name, "/"), "{link}");
		}
	}
}

/// The page a link names reaches the product, without the gateway's own query, which only picks
/// the stack. A link opens what the gateway opens in a browser, so a path name is read in any
/// case and loses a final `.dot` but not the stack's own TLD, and a link typed without a scheme,
/// which comes back as `http`, opens the same product.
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
		("https://testnet.li/My-App.Dot/X?network=previewnet", "my-app", "/X"),
		("https://testnet.li/sub.my-app.dot?network=previewnet", "sub.my-app", "/"),
		("https://testnet.li/my-app.testnet?network=previewnet", "my-app.testnet", "/"),
		("http://my-app.testnet.li/?network=previewnet", "my-app", "/"),
		("http://testnet.li/sub.my-app?network=previewnet", "sub.my-app", "/"),
	];
	for (link, name, path) in cases {
		assert_eq!(gateway.page(&parsed(link)), page(&format!("{name}.testnet"), path), "{link}");
	}
}

/// Only the two forms of this gateway name a product. A path of one label, such as `/pay`,
/// stays the host's, and a link for another stack on the same gateway is refused.
#[test]
fn a_gateway_refuses_links_it_does_not_give() {
	let gateway = gateway("https://testnet.li/?network=previewnet");
	let refused = [
		"https://testnet.li/pay?network=previewnet",
		"https://testnet.li/?network=previewnet",
		"https://my-app.testnet.li/",
		"https://my-app.testnet.li/?network=other",
		"https://my-app.testnet.li:8443/?network=previewnet",
		"https://user@my-app.testnet.li/?network=previewnet",
		"https://sub.my-app.testnet.li/?network=previewnet",
		"https://my-app.dot.li/?network=previewnet",
		"https://testnet.li/a..b?network=previewnet",
		"https://testnet.li/xn--a.b?network=previewnet",
	];
	for link in refused {
		assert_eq!(gateway.page(&parsed(link)), None, "{link}");
	}
	let local = self::gateway("http://localhost:5173/?network=previewnet");
	assert_eq!(local.page(&parsed("https://my-app.localhost:5173/?network=previewnet")), None);
	let nested = self::gateway("https://gateway.example/gw/?n=x");
	assert_eq!(nested.page(&parsed("https://gateway.example/other/sub.my-app?n=x")), None);
}
