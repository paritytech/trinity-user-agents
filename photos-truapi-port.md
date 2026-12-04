# Porting web3-storage photos onto TrUAPI

Goal: find the TrUAPI functions web3-storage needs by moving the photos app
(`web3-storage/user-interfaces/photos`) onto a TrUAPI host one piece at a time,
using the local `@parity/truapi` client and a `truapi-host` built from this
checkout. Each place where nothing in TrUAPI fits is a candidate protocol
addition.

## Status

| Piece | State |
|---|---|
| Account and signing | Ported. Photos uses the host's product account for `photos.dot`; transactions go through `signing.createTransaction`, provider request signatures through `signing.signRaw`. |
| Chain connection | Ported. Photos reaches its parachain through the host's chain service via a PAPI `JsonRpcProvider` (`src/lib/host-chain-provider.ts`). Needs the CLI routing fix below. |
| Storage provider requests | Not ported. Still plain `fetch` calls, allowed by the sandbox's network permission check. |

The full flow (create library, album, upload, lightbox) works with the
account, signing and chain connection on the host.

## Setup

- Chain and provider from web3-storage: `just start-chain`, `just start-provider`
  (provider on port 3333).
- Stack descriptor: `target/stacks/photos-local.json`. It is the paseo-next-v2
  descriptor plus a `Web3Storage` chain (para 4000, `ws://127.0.0.1:2222`, genesis
  `0x49bffaaa95837d4159e62ce0618ce330e32ce00e2b2fc9015e42ee71ced82b71`) and a
  `storage-provider` service (`http://127.0.0.1:3333/`), with id `photos-local`.
  The genesis changes if the local chain is rebuilt.
- Photos links the local client:
  `"@parity/truapi": "link:../../../trinity-user-agents/js/packages/truapi"`, with
  the checkout allowed in `vite.config.ts` `server.fs.allow`.
- `user-interfaces/photos/.env.local` holds `VITE_PHOTOS_PARACHAIN_GENESIS`.
- `index.html` loads `http://127.0.0.1:9955/bootstrap.js` (local only, not
  committed).
- Host: `make headless` builds the debug binary, then from photos:

  ```bash
  ../../../trinity-user-agents/target/debug/truapi-host dev --session photoslocaldev \
    --app-port 5178 --product-id photos.dot \
    --stack ../../../trinity-user-agents/target/stacks/photos-local.json -- pnpm dev
  ```

- The host account `5D2NsUmr1Y9sgZWcqrFJsQqCZKnE9R3umDFDzpwaK2FaAgBa` was funded
  with 1,000 UNIT from Alice on the local parachain.

## Where the changes are

- trinity-user-agents, branch `feat/route-every-stack-chain`, uncommitted: CLI
  routing fix, tests, README and SPEC updates, and
  `.changeset/cli-route-every-stack-chain.md`.
- web3-storage working tree, uncommitted, applied from patches in `target/`:
  - `photos-host-wallet.patch`: host account and signer, `host` wallet mode,
    `@polkadot-api/signers-common`.
  - `photos-extension-order.patch`: transaction extensions in runtime order,
    `@polkadot-api/substrate-bindings`.
  - `photos-host-chain.patch`: host chain provider, optional provider argument
    on the shared `connectToChain`, `VITE_PHOTOS_PARACHAIN_GENESIS`.
  - `photos-chain-ordering.patch`: holds operation events until the reply that
    starts the operation.
  - `photos-host-chain-trace.patch`: temporary console trace of the provider's
    traffic. Remove with `git apply -R` when done.

## Solved

1. **`make dev` fails on a fresh checkout.** `hosts/dotli` pins
   `cab2e0ffdeae95557c6a19007dfc1a641e908304`, which no longer exists on
   dotli-community: the PR #426 branch was rewritten before it merged as
   `f3e02f3ba`. Nothing in CI fetches the submodule (the dotli e2e job has been
   `if: false` since May), so it went unnoticed. Worked around by using
   `truapi-host dev` instead of dotli. The pin itself is still broken; see open
   issues.
2. **`BadProof` on every host-signed transaction.** For runtimes without
   `VerifyMultiSignature` the host builds a V4 transaction and writes extension
   bytes in the order the caller sends them. PAPI's nonce enhancer puts
   `CheckNonce` first, while the runtime declares it after `CheckMortality`.
   Fixed in photos by sorting extensions into the order the runtime metadata
   declares before calling `createTransaction`, as PAPI's own signer does.
3. **`Payment` error.** The new host account had no funds on the local
   parachain. Funded from Alice.
4. **Photos reached Paseo People instead of its own chain.** The CLI routed only
   People, Asset Hub and Bulletin, and answered every other genesis hash with
   People, without an error. Fixed on `feat/route-every-stack-chain`: the CLI
   routes every chain the stack lists to its own endpoint and checks each
   endpoint's genesis before a command runs. Tests
   `a_chain_in_another_role_reaches_its_own_rpc_node` and
   `the_relay_reaches_its_own_rpc_node` fail without the fix. The full CLI suite
   and clippy on the CLI crate pass.
5. **Photos hung on "Connecting to chain…".** The host can deliver an
   operation's follow events before the reply that starts the operation, and
   PAPI drops events for an operation it has not been told about. Fixed in the
   photos provider by holding those events until the reply is sent.
6. **`dev` froze on the Corepack prompt.** The wrapped command runs in its own
   process group and cannot read the terminal. Worked around by downloading pnpm
   once outside `dev`.
7. **`pnpm dev` asked for `wasm-bindgen-cli`.** A web3-storage setup
   requirement: `cargo install wasm-bindgen-cli --version 0.2.114 --locked`.

## Open issues

### TrUAPI and the host

1. **V4 extension order is undocumented.** `createTransaction` on a V4 runtime
   needs extensions in runtime order; the V5 path accepts any order and the
   protocol docs say nothing. Either document the requirement or make V4 order
   them by metadata like V5 does.
2. **`getChainInfo` names only four chains.** `ChainIdentifier` is
   `Relay | AssetHub | People | Bulletin`, so a product cannot ask the host for
   the genesis of a chain like `Web3Storage` that its stack declares. Photos is
   configured with the genesis instead.
3. **`feature_supported` still answers for three roles.** After the routing fix
   the CLI routes every listed chain, but `feature_supported` says only People,
   Asset Hub and Bulletin are supported. A test keeps it in line with
   `getChainInfo`, and the CLI gives the core no relay, so changing it is tied to
   issue 2.
4. **Unknown genesis hashes still go to People.** A genesis the stack does not
   list is answered by People without an error. The all-zero SSO sentinel needs
   that fallback; other hashes probably should fail instead.
5. **Operation events can arrive before their "started" reply.** Any JSON-RPC
   adapter over the host's chain service has to reorder them. The published
   `@parity/product-sdk-host` adapter does not, as far as its source shows.
6. **`truapi-host dev` cannot pass terminal input** to the wrapped command.
7. **The stack's `storage-provider` service is read by nothing.** Photos does
   not need it, since it finds providers on-chain through
   `StorageProviderApi.provider_info`.
8. **Only the CLI was checked.** Whether dotli and the mobile hosts route chains
   outside the three roles is unknown.

### Repository

9. **`hosts/dotli` pin is unfetchable.** Move it to `f3e02f3ba` (the merged
   dotli-community PR #426) so `make dev` works on a fresh checkout.
10. **Docs describe a CI job that is disabled.** `docs/local-e2e-testing.md` and
    the `truapi-definition-of-done` skill say CI runs the dotli e2e on every PR.

### Storage provider requests (not ported yet)

Photos makes six kinds of request to the provider:

| Flow | Request | Signed |
|---|---|---|
| Create library | `POST /negotiate` | No |
| Upload | `PUT /node`, one per chunk and internal node, concurrent | Yes, each |
| Upload | `POST /commit` | Yes |
| Read | `GET /commitment` | Yes |
| Read | `GET /mmr_proof` | Yes |
| Read | `GET /read` (known size) or `GET /node` (tree walk) | No |

11. **Signing frequency.** Every signed request is a separate `signRaw`. One
    photo upload means dozens, and every read signs two more. In `dev` they are
    approved automatically; on a real host each may be a user confirmation.
    Not yet verified which `signRaw` calls prompt.
12. **Raw provider HTTP.** Either keep the requests as permissioned `fetch`, or
    add TrUAPI storage functions so the host talks to the provider. The second
    makes the host aware of web3-storage.
13. **Volume.** Whatever replaces the requests has to carry many concurrent
    chunk uploads and reads without a host round trip per chunk becoming the
    bottleneck.

## Next steps

1. Count the `signRaw` calls one photo upload and one read make, and check the
   host's confirmation rules for `signRaw` on a real (non-`dev`) host. That
   decides whether issue 11 is practical or only theoretical.
2. Decide how provider requests should work under a host (issue 12): permissioned
   `fetch` with a scoped authorization, or TrUAPI storage functions. Draft an RFC
   with the `rfc` skill once the direction is clear.
3. Decide issues 2 to 4 together: how a product looks up a non-Trinity chain,
   what `feature_supported` answers for it, and whether an unknown genesis fails.
4. Open a pull request for `feat/route-every-stack-chain` after running
   `make fmt-check` with the pinned nightly and the full workspace checks.
5. Fix the `hosts/dotli` pin (issue 9) and the stale docs (issue 10).
6. Remove the trace patch from photos, and keep the photos changes on a branch in
   web3-storage.
