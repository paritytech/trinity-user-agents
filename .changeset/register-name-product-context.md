---
"@parity/truapi": patch
---

`truapi-host register-name` proves People-ring membership in the context the `DotnsGateway` pallet verifies: the personhood product's context at index 3, `blake2b256("product/peopl." ‖ network suffix ‖ "/" ‖ index_bytes(3))`, with the suffix read from Asset Hub's `NetworkSuffix` storage.
