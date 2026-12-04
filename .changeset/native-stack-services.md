---
"@parity/truapi-host": minor
---

Native hosts can take the services and contracts their own features use from the stack the core runs. `StackStatus`
has a `services()` method in Swift and Kotlin that gives the DUB, TURN and IPFS gateway URLs, the dotNS registry and
content resolver, the `AccountDataStore` contract and the Coinage instance its descriptor names. `BundledStack` has a
`readStatus` method that takes the core's database directory and gives the status a runtime built on that stack and
directory starts with: the bundled copy, or a newer one the core stored. A host reads it before it builds the runtime,
so its features use the same stack as the core from launch. `bundledStatus` gives the bundled copy's status alone, for
a host whose database does not open or whose stored copy lacks a service it needs. Web hosts are unchanged.
