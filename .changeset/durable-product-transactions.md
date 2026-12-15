---
"@parity/truapi": minor
---

`truapi.signing.createAndSubmitTransaction` registers a call the user confirmed as one of the product's durable transactions. The host builds, signs and broadcasts every attempt, retries the failures the retry rules name, and tracks the call across restarts. `truapi.signing.submitTransaction` hands over a mortal transaction the product signed, which the host tracks and never retries. `queryGroup`, `observeGroup` and `listGroups` read the caller's groups. Only native signing hosts serve the five calls, on Asset Hub and People. The browser and pairing hosts answer `Unsupported`.
