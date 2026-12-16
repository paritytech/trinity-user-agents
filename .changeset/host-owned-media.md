---
"@parity/truapi": minor
"@parity/truapi-host": minor
---

The `Media` service lets a product hold audio, video and screen-sharing calls that the host runs. The product gets session handles, call state and picture rectangles, and never media streams, SDP, ICE or peer addresses. It uses wire trait 218, a prototype number that can change while the realtime media RFC is under review. A host that passes no media backend answers `Unsupported`. `@parity/truapi-host/web` exports `createBrowserMediaBackend` for browser hosts. A request takes a `timeoutMs` option, because setting up a call can wait on the wallet for longer than the default.
