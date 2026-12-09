---
"@parity/truapi": minor
"@parity/truapi-host": major
---

`truapi.signing.createAndSubmitTransaction` takes a SCALE-encoded call for one of the caller's accounts on Asset Hub or People. The host decodes it against the chain's metadata and asks the user to confirm it, unless the account is the caller's own. The host does not register, sign, broadcast or retry the call yet. An approved call answers `Ok`, and nothing reaches the chain. Only native signing hosts serve the call, and the browser and pairing hosts answer `Unsupported`.

`confirmUserAction` receives a new review, `Content`, whose contents the core renders in full. It names the asking product with the name and icon its manifest gives it, the account that signs, the call's pallet and function, and the whole call as JSON. A host shows these as given and answers approved or rejected. Hosts that match on the review's tag must handle `Content`.
