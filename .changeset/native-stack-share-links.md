---
"@parity/truapi-host": major
"@parity/trinity-stack": minor
---

Product share links follow the stack's `web-gateway`. `Stack.productShareUrl(productId:)` gives `https://browse.dot.li/`
for `browse.dot` and `https://dot.li/app.dim2` for `app.dim2.dot`, because the gateway's certificate covers one label
only. A development product, a stack without a gateway, and a product whose link the gateway would open as another one,
such as `app.dot.paseo`, get no link. `Stack.parseProductLink(input:)` reads both forms, and only on the stack's own
gateway.

`productIdShareHost` and `Stack.parseProductShareHost` are removed, and `Stack.productShareHosts()` is now
`productShareHost()`. In Rust, `trinity_stack::WebGateway` builds and reads these URLs. `webUrl` refuses a name with a
label no URL host takes, such as `xn--a`, in the path form too.
