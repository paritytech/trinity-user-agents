---
"@parity/truapi": major
"@parity/truapi-host": minor
---

`statementStore.submit` version 2 answers with how far the statement got: `Stored` when a Statement Store node accepted it, `Broadcast` when a host on the light client handed it to the network and no store confirmed holding it. A store can still drop a broadcast statement, for instance when the signer's account is full, and the product is not told. A version 1 caller still gets an empty success. A product built against this version needs a host that serves version 2 of `statementStore.submit`. Hosts from 0.27 refuse it with `UnsupportedVersion`, which products see as `Unsupported`, and earlier ones answer with `MalformedFrame`. A web host on the light client updates `@parity/truapi-host` and `@parity/truapi-provider` together: with an older provider, a statement that was only broadcast is reported as `Stored`.
