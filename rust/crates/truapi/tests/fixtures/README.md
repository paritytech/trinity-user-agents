# Test fixtures

Frozen chain data for the offline unit tests. Nothing here is loaded at runtime; every
file is reached through `include_bytes!` from a `#[cfg(test)]` path, so none of it reaches
the wasm bundle. The iOS app's tests also read `paseo-next-asset-hub-metadata.scale`.

## Metadata

Raw `RuntimeMetadataPrefixed`, which is what `statement_allowance::extension::Metadata::decode`
expects.

| File | Chain | Metadata | Spec | Captured | Declares |
|---|---|---|---|---|---|
| `paseo-next-v2-metadata.scale` | Paseo Next v2 | V14 | | | `AsResources`, three-field allowance info |
| `paseo-next-v2-metadata-v16.scale` | Paseo Next v2 | V16 | 3000000 | 2026-09-03 | `AsResources`, four-field allowance info; `Resources` slot budgets as view functions |
| `paseo-next-asset-hub-metadata.scale` | Paseo Asset Hub Next | V16 | 3000000 | 2026-09-03 | `AsPgas`, `Pgas`, `MembersSubscriber` incl. `CurrentGeneration` |
| `paseo-next-asset-hub-3004000-metadata.scale` | Paseo Asset Hub Next | V16 | 3004000 | 2026-10-22 | `Scarcity`, whose `Nft` has `moves`; extension pipeline version 1 with `VerifyMultiSignature` and `AsScarcity` |
| `paseo-next-asset-hub-3007000-metadata.scale` | Paseo Asset Hub Next | V16 | 3007000 | 2026-12-17 | `Scarcity`, whose `Instances` value is a `Location` (`Purse` or `Contract`) and which has `ContractNfts` |
| `bulletin_paseo_metadata.scale` | Polkadot Bulletin (Paseo) | V14 | 1000020 | | preimage and storage calls |

The two paseo-next-v2 fixtures deliberately disagree about arity: V14 predates the
`revision` field, and `the_two_fixtures_disagree_about_the_allowance_arity` pins that.

Capture with the subxt CLI:

```bash
subxt metadata --url wss://<endpoint> --version 16 -f bytes > <name>.scale
```

Read the spec version from `state_getRuntimeVersion` at the same time and record it above.
Blank cells are fixtures that predate this README.

## Storage values

Storage values are decoded against the metadata fixture's own type registry, so a storage
fixture and the metadata beside it are a matched pair. Capture both from the same runtime,
and replace both together. Re-capturing metadata alone will fail
`captured_ring_roots_project_to_their_revisions` if the record layout changed.

| File | Storage | Chain | Generation | Block | Captured |
|---|---|---|---|---|---|
| `paseo-next-asset-hub-ring-5-roots.scale` | `MembersSubscriber.RingRoots[(generation, LitePeople, 5)]` | Paseo Asset Hub Next | 0 | `0xf25d4e330ade1ce230695976f019df50cdaf97c96b6996838af93b68550654f3` | 2026-08-17 |
| `paseo-next-asset-hub-nfts-by-owner.scale` | `Scarcity.NftsByOwner[0xfa7c…5644]` | Paseo Asset Hub Next | | `0xc333a433635dd26b1008b079ddabe464852812ff7d79bf11fe3e14144454024c` | 2026-10-21 |
| `paseo-next-asset-hub-instances-66853.scale` | `Scarcity.Instances[66853]` | Paseo Asset Hub Next | | `0x620b88ff4b5008d13a4604fa97813445c2102bbb079f8d88a292fd028333e23b` | 2026-12-17 |
| `paseo-next-asset-hub-nfts-by-owner-66853.scale` | `Scarcity.NftsByOwner[0x789f…201d]` | Paseo Asset Hub Next | | `0x620b88ff4b5008d13a4604fa97813445c2102bbb079f8d88a292fd028333e23b` | 2026-12-17 |

The tests decode every storage value here against the 3007000 metadata, which
`ASSET_HUB_METADATA_BYTES` names. The first `NftsByOwner` value was captured at 3004000 and
holds instance 330 of item 13 in collection 27. It still pairs with the 3007000 metadata,
because `Nft` has the same layout in both runtimes. Replace it once that layout changes.
The tracker tests feed it through the real key encoding and value decoding, so a pallet
change that renames or retypes a field fails them.

The 3004000 metadata stays for the extrinsic, EVM contract and product transaction tests,
which load it directly.

The `Instances` value is a `Location::Purse` naming the key `0x789f…201d`, and the second
`NftsByOwner` value is what that key holds: instance 66853 of item 6 in collection 27. The
`Scarcity` chain tests read the instance through both, so a change to the type of the
`Instances` value fails them.

Ring 5 holds `[105, 106, 108]`. The skipped 107 is the case that distinguishes testing the
newest held root from testing the oldest, and freezing it makes that case permanent
instead of dependent on a chain window that moves. Of the fourteen lite-people rings
holding roots at that block, it was the only one that was not contiguous.

The generation column is what the key's first term has to be to address this value.
It is 0 because the block predates the generation term, so at that block the entry was
addressed by the two remaining keys, and `MembersSubscriber.CurrentGeneration` is still
unset on paseo Asset Hub Next, which reads as 0 through its `ValueQuery` default. A
capture taken after the first rebuild has to record the generation it was read under, or
the key recipe below will not reach it. The offline tests build the key from a synthetic
generation and assert it separately, so they do not depend on this value.

There is no CLI for a storage read by raw key. Build the key the way `pgas::ring_roots_key`
does, then call `state_getStorageAt`:

```
twox_128("MembersSubscriber")
  ‖ twox_128("RingRoots")
  ‖ twox_64_concat(current_generation_u32_le)
  ‖ blake2_128_concat(b"pop:polkadot.network/people-lite")
  ‖ blake2_128_concat(ring_index_u32_le)
```

```bash
curl -s -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"state_getStorageAt","params":["0x<key>","0x<block>"]}' \
  https://paseo-asset-hub-next-rpc.polkadot.io
```

Read `MembersSubscriber.CurrentGeneration` first. The generation uses `Twox64Concat`; the
collection and ring index use `Blake2_128Concat`.

## Materials

Shaderlab's conformance vectors for materials, copied verbatim. The material tests must agree
with every case.

| File | From `paritytech/shaderlab-spa` | Covers |
|---|---|---|
| `materials/material-format.v1.json` | `main` at `66dd4552` | format version 1: verdicts, error codes, IDs |
| `materials/body-seed.v1.json` | `main` at `66dd4552` | the noise seed of a body's id |
| `materials/noise.v1.json` | `main` at `66dd4552` | the noise image of a seed |

`materials/compiled.v9.json` is not a vector but Shaderlab's own output: the shaders its
compile step (`packages/shader/src/compiler.js` on `main`) writes for each material the
shader tests use. The vertex shader and the float fallback's helpers, the same for every
material, are written once. Regenerate it from a shaderlab-spa checkout of `main`:

```bash
( cd <shaderlab-spa> && bun install --ignore-scripts --filter @shaderlab/shader )
bun scripts/shaderlab-shader-fixtures.ts <shaderlab-spa> > \
  rust/crates/truapi/tests/fixtures/materials/compiled.v9.json
```

## Recapturing

A re-captured fixture can change shape silently. Two tests exist to catch that rather than
letting it surface as a runtime panic inside `validate_transaction`:
`the_asset_hub_fixture_declares_the_pgas_claim_shape` pins the `AsPgas::Claim` arity, and
`the_captured_asset_hub_artefacts_load` pins the metadata version. Update the table above
whenever a file is replaced.
