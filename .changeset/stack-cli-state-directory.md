---
"@parity/truapi": minor
---

Each stack now has its own state directory under `<base-path>/v2`, so a fork no longer starts with its source's user,
pairings and product data. The built-in networks keep their existing directories. `network-check` prints the
directory's name as `state_directory`.

The CLI runs its stack through the core, as the apps do. A built-in network starts from the copy this release ships, or
from a newer one kept in its state directory. If that copy was never fetched, or was last fetched over an hour ago, a
command fetches the published descriptor first and waits up to 3 seconds for it. The first command run with a `--stack`
link or URL fetches that descriptor and keeps it in the state directory too. When an endpoint or light spec fails the
checks, the CLI fetches the descriptor again before it fails. A host that keeps running warns when a newer descriptor
moves an RPC URL, the `dub` service or `dotns.popController`, since it picks those up only on restart. Commands without
`--base-path`, such as `network-check` and `attest`, read `TRUAPI_HOST_BASE_PATH` too, so they keep the stack's copy
in the same place as the hosts. Like the apps, the signing host now runs NFT backup
recovery, because the stack it runs names the descriptor's `accountDataStore` contract.

Breaking: a `--stack` that isn't a built-in network starts empty after the update, with a new signer and no pairings.
The default session's accounts are also kept per stack, so a host still on the default session gets a new auto account,
and an `--account` name from before the update fails. Start with `--session <username>` instead. The update doesn't
delete old data, and `/session --mnemonic` imports an old signer.
