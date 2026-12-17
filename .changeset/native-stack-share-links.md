---
"@parity/truapi-host": major
"@parity/trinity-stack": minor
---

Product share links follow the `web-gateway` of the stack a build bundles. The native `Stack` gets
`productShareUrl(productId:)`, which gives `https://browse.dot.li/` for `browse.dot`. A name of several labels goes in
the gateway's path, since the gateway's certificate covers one label only, so `app.dim2.dot` gives
`https://dot.li/app.dim2`. A development product, or a stack without a gateway, has no share link. `productShareHosts()`
returns the gateway's host, and `parseProductLink(input:)` reads links in both forms. A link must carry the gateway's
query, such as `?network=previewnet`. A share link on another network's gateway is not a product link: on a `paseo`
stack, `https://game.dot.li/` does not open `game.paseo`.

The free function `productIdShareHost` and `Stack.parseProductShareHost` are removed. Hosts build share links with
`Stack.productShareUrl` and read them with `Stack.parseProductLink`.

In Rust, `trinity_stack::Descriptor::web_gateway` returns the stack's `WebGateway`. Its `url` builds the URL a dotNS name
opens at, and `page` reads such a URL back as the name and the page within it.
