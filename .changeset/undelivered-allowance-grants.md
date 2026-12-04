---
"@parity/truapi": patch
"@parity/truapi-host": minor
---

A signing host finishes an allowance registration it has submitted even when the product's `resource_allocation.request` is withdrawn while the chain's answer is in flight. It records every registration that reaches the chain as owed to the product in the `UndeliveredGrants` core storage slot, and clears the record only when a request that was granted the resource ends with its answer on the way to the product. The product's next request for a resource it is owed is answered from that registration, so a withdrawn or failed request costs the person one slot rather than one per retry. A withdrawal seen before the registration is submitted spends nothing. Hosts back `UndeliveredGrants` with the same store as `AuthSession`, shared the same way: a host that routes core storage slots by key routes it with `AuthSession`.
