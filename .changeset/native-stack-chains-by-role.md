---
"@parity/truapi-host": major
"@parity/truapi": minor
---

A native host keeps a stack's chains under their roles in the descriptor, such as `People`. A build no longer gives each
chain an id of its own.

`truapi-host stack verify --config <build config> --chain-facts <file>` also checks the file with the chain facts. It
refuses one that was written for another stack, has no entry for one of the chains, or does not describe the payment
asset the config gives an id to.

When a chain cannot be read from any of its nodes, `truapi-host stack chain-facts` now waits 5 seconds before it asks
them again, and 10 seconds before the third and last attempt. Most chains of the test networks have a single node, so
there is no other one to ask in the meantime.

Breaking: the core refuses a build config that has `chainIds`, so remove the field. A host uses `HostChain.role` where
it used `HostChain.chainId` or `BundledStack.chainId(role)`. `StaleChainCaches.roles` replaces `chainIds`, and
`PaymentAsset.chain` and `issuerChain` replace `chainId` and `issuerChainId`.
`StackServices.chainFacts(databaseDirectory:bundled:)` gives its facts by role. A host that stored data under the old
ids moves it to the roles or drops it. The core used to give an imported stack's chains ids that are safe in a file
name. A role can be any text, such as `../x`, so a host that names files after chains has to make it safe first.
