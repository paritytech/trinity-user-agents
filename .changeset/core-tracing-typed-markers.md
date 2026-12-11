---
"@parity/truapi": major
"@parity/truapi-host": major
---

A `tracing` warning or error raised anywhere in the crate stays on the device. `truapi.tracing.warn` and `truapi.tracing.error` are `Local`, so what leaves the core is a named condition rather than whatever free text a call site wrote.

Fourteen markers carry the conditions worth exporting. At warn there are `truapi.chain.call_failed`, `truapi.chain.follow_interrupted` and `truapi.funding_provider.cancel_answer_unfit`. At error there are six `truapi.wire.*` frames the core could not act on, two `truapi.durable.*` faults and three `truapi.funding_store.*` faults. Each carries counts and labels drawn from the core's own types, never a message.

The bridge's own markers stop carrying an error's own sentence. A `truapi.ws_bridge.` detail is now a socket error's kind, a WebSocket error's variant, a product runtime error's variant, or a connection's port, so the fifteen of them that leave the device carry neither a peer's address nor whatever text an error wrote about one.

The follow budget marker stops carrying a sentence. `truapi.chain.follow_budget_reached` carries the chain, how many follows hold a slot and the budget, then counts over those follows: how long the longest has held one, how long any has gone without a call, how many have never had one, how many have lost their receiver, and the calls they have taken between them. A slot nobody is reading can be told from honest load without reading a line. The line that names each follow stays on the device.

Every `error!` in this crate has a marker. The catch-all also carried every untargeted warning here, and every warning and error a sibling crate raised, since the prefix it matched covers `truapi_provider` and `truapi_server` as well. Those all stay on the device now.

A condition that can repeat reports once over a connection, or once a table, rather than once an occurrence, so a product framing every call wrongly and a store left behind by a format bump each cost one event and a count.

A host gives every marker its own rate budget. The two catch-alls become fourteen named markers, so the core holds thirty-one budgets where it held nineteen.

The table holds 75 markers, 31 of them exported.
