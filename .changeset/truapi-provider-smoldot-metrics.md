---
"@parity/truapi-provider": major
---

The embedded light client runs smoldot 8 and smoldot-light 6, so legacy runtime calls such as `state_call` reuse a
runtime the client already holds instead of downloading the runtime code again at every new block.

`provider.metrics(genesisHash, intervalMs)` watches the counters and gauges smoldot keeps for a chain something is
connected to. The first `next()` on the returned watch resolves at once with a `ChainMetrics`, and each later one
resolves at least the interval after the one before. The interval runs from 1 ms to `2 ** 31 - 1` ms. Each metric
carries smoldot's name for it and its kind, `counter` or `gauge`, with one value per combination of labels. smoldot
marks the list of metrics and their labels unstable. The watch does not keep the chain running and ends when the
chain stops. Until then it takes one of the 32 slots connections use, and `watch.close()` hands it back. A connection
forwards `sudo_unstable_*` calls before the chain syncs, as it does `lifecycle_unstable_*` calls.

Breaking: `ChainLifecycle.peers` is an object with the number of peers on each notifications protocol. Its fields
are `blockAnnounces`, `transactions`, `grandpa` and `statement`, and `peers.blockAnnounces` is the number it
replaces. The `lifecycle_unstable_followEvent` notifications a connection forwards carry `peers` in the same shape.
