---
title: "Several contract reads in one request, through the Multicall3 contract"
type: design
status: draft
author: marian-radu
created: 2026-12-07
pr: 2560
---

# Several contract reads in one request, through the Multicall3 contract

## Summary

The TrUAPI core sends one request for each contract read. [Multicall3](https://github.com/mds1/multicall3) is a contract
that dotNS deploys, and its `aggregate3` function makes a list of calls inside one pallet-revive call. This design
proposes `MulticallClient`, a new core type that holds the address of the Multicall3 contract. Its `aggregate3` method
calls the contract function of the same name, so several calls, to one or several contracts, go out in one request. The
existing functions, `EvmContractCaller::read` and `read_batch`, do not change.

This design also proposes `multicall`, a helper for the core's reads of the dotNS contracts. It is a free function that
uses `MulticallClient` to aggregate several calls to one contract into one request.

## Motivation

The core has two functions for contract reads:

- `EvmContractCaller::read` makes one call in one request.
- `read_batch` makes several calls to one contract, one request per call.

Both functions send each call to the runtime API `ReviveApi_call`, and the requests of `read_batch` go out in parallel.

So N calls are N independent requests, and each request adds its own overhead:

- Over JSON-RPC, each request is one `state_call`, and the node executes the runtime to answer it.
- On the light client, each request is one call-proof request to a full node, and the proof carries the code of the
  called contract.

The overhead of the independent requests is not measured.

One multicall request also helps in the following ways:

- With the cold/hot pricing from [polkadot-sdk#12673](https://github.com/paritytech/polkadot-sdk/pull/12673), only the
  first call to a contract inside one multicall request adds the code of that contract to the proof size of the request.
  In separate requests, every call adds it.
- A `chainHead_v1_follow` subscription allows a limited number of operations at the same time (16 on a full node). One
  multicall request is one operation, where separate requests are one operation for each call. Today the contract reads
  use the legacy `state_call`, where this limit does not apply.

Areas that would benefit from one request for several contract calls:

- **Profile records.** The type `ProfileRecordLocation` finds and reads the profile record of one username. Three of its
  contract reads are calls to the protocol registry: `tld()`, `get("registry")` and `get("contentResolver")`. They do
  not depend on each other, so one multicall request could hold all three.
- **The identity lookup.** The function `classify_labels` classifies the labels of an account into a lite username and a
  full username. Its contract reads are `isPopIssued` calls to the PoP controller, at most one for each label, one after
  the other. These reads do not depend on each other, so one multicall request could hold several of them.

## Requirements

1. Several contract reads go out as one request.
2. The request goes through the Multicall3 contract that dotNS deploys.
3. The request returns one result per call, in call order, as `read_batch` does.
4. `MulticallClient` sits next to the other contract reads, stays general and uses no dotNS types.

## Out of scope

- Signed transactions through the Multicall3 contract.
- The API exposed to products. It is postponed until there is demand from products.
- A full implementation of all the functions that the Multicall3 contract exposes.
- A fallback to single reads inside `multicall`. On a stack without a Multicall3 contract, each caller should implement
  its own fallback.
- Automatic splitting of a multicall request into chunks that fit the weight limit.

## Design

### `MulticallClient`

`MulticallClient` is the core's interface to the Multicall3 contract. Each function of the contract that the core uses
becomes one method with the name of that function. This design proposes one method, `MulticallClient::aggregate3`. The
method sends its request with `run_call`, a function that its caller passes and that runs one contract call and returns
its return data, so the client depends on no transport. `EvmContractCaller::read` can run such a call.

```rust
/// One call of a multicall request.
pub struct AggregatedCall(Call3);

impl AggregatedCall {
    pub fn new(contract: [u8; 20], input: Vec<u8>, on_failure: OnFailure) -> Self
}

/// What a multicall request does when one of its calls fails.
pub enum OnFailure {
    /// The multicall request continues when the call fails.
    Continue,
    /// The whole multicall request fails when the call fails.
    FailRequest,
}

pub struct MulticallClient {
    address: [u8; 20],
}

impl MulticallClient {
    /// Runs `calls` in one multicall request and returns one result per call, in call order.
    pub async fn aggregate3(
        &self,
        run_call: impl AsyncFnOnce(&[u8; 20], Vec<u8>) -> Result<Vec<u8>, EvmContractError>,
        calls: Vec<AggregatedCall>,
    ) -> Result<Vec<Result<Vec<u8>, EvmContractError>>, MulticallError>
}

/// Why a multicall request failed as a whole.
pub enum MulticallError {
    /// The request to the Multicall3 contract failed.
    CallError(EvmContractError),
    /// The Multicall3 contract returned data that the client could not decode.
    DecodeError { detail: String },
}

pub enum EvmContractError {
    // The existing variants stay.

    /// The call failed without return data.
    FailedWithoutReturnData,
}
```

`AggregatedCall` wraps the contract's `Call3` struct. With `OnFailure::Continue`, the multicall request continues when
that call fails.

### The address of the Multicall3 contract

The core does not know the address of the Multicall3 contract today. dotNS
[deploys its own copy](https://github.com/paritytech/dotns/blob/master/DEPLOYMENTS.md#multicall3), at an address that
can differ between stacks, so the core cannot use the well-known address of Multicall3 on other EVM chains,
`0xcA11bde05977b3631167028862bE2a173976CA11`. The core cannot read the address from the dotNS protocol registry either,
because dotNS no longer registers Multicall3 there.

[RFC: Trinity stack descriptor](https://github.com/paritytech/trinity-user-agents/blob/main/docs/rfcs/trinity-stack-descriptor.md)
puts the address in the stack descriptor, under `dotns.multicall3`. Every bundled stack has a Multicall3 address in its
descriptor.

The proposal is that `Stack` keeps the address, and a new `Stack::multicall_address()` returns it as an
`Option<[u8; 20]>`, as `Stack::account_data_store()` does. The code that holds the `Stack` builds the `MulticallClient`
from this address and passes it to the code that makes the reads.

A refresh of the descriptor that changes the Multicall3 address needs no live update, because the core applies a changed
`Stack` only at its next start.

The Multicall3 contract exists only on Asset Hub, so the `run_call` that a caller passes to
`MulticallClient::aggregate3` must run its call on Asset Hub.

### The dotNS helper `multicall`

The core reads the dotNS contracts in functions such as `classify_labels`. These functions make their reads through the
trait `DotnsTransport`, which has `view` for one call and `views` for several calls to one contract.

The proposal is one free function, `multicall`, that these functions can call:

```rust
/// Reads independent contract views for one destination in one request, through the Multicall3 contract.
pub async fn multicall<T: DotnsTransport + ?Sized>(
    transport: &mut T,
    client: &MulticallClient,
    dest: &[u8; 20],
    inputs: Vec<Vec<u8>>,
) -> Result<Vec<Result<Vec<u8>, EvmContractError>>, MulticallError>
```

`multicall` takes `dest` and `inputs` as `views` does, because every group of independent reads in the core goes to one
contract today. The first implementation passes `OnFailure::Continue` for every call, so the function returns one result
for each input. A parameter for `OnFailure` can follow when a caller needs one.

`multicall` and the view functions of `DotnsTransport` behave differently. With `view` and `views`, every call is its
own request, so a failed request fails only its own call. In a multicall request, a failed call can lose its cause, and
the request can fail as a whole.

### When not to use a multicall request

- **A caller with one call.** `MulticallClient::aggregate3` is for a caller that usually has several calls. A caller
  that always has one call should continue to use `EvmContractCaller::read`, because the Multicall3 contract would only
  add overhead.
- **Calls that depend on each other.** A call in a multicall request cannot use the result of another call in the same
  request. Steps that depend on each other, such as reading the address of the protocol registry and then reading from
  the registry, still need one request each.
- **A call whose revert without data is an answer.** A Solidity contract without a fallback function reverts without
  data for a function that it does not have. In a multicall request, such a revert and a trap both give
  `FailedWithoutReturnData`, so a caller that must tell them apart needs a single read.
- **A call whose result depends on `msg.sender`.** A contract function can read `msg.sender`, the address that called
  it. In a direct call, `msg.sender` is the address of the account that the core's reads use. In a multicall request, it
  is the address of the Multicall3 contract, so a function whose result depends on `msg.sender` can return a different
  result.

### Error handling

- **A failed call in a multicall request.** For each call, the Multicall3 contract returns a `success` flag and the
  return data. It does not return why a call failed. In pallet-revive, a failed call returns data only when it reverted.
  So `MulticallClient::aggregate3` reports a failed call with return data as `EvmContractError::Reverted` with the
  revert reason. It reports a failed call without return data as `EvmContractError::FailedWithoutReturnData`, which can
  be a revert without data, a trap or an exhausted limit.
- **A failed multicall request.** The whole request fails when the call to the Multicall3 contract fails, for example
  because a call with `OnFailure::FailRequest` failed and the Multicall3 contract reverted, or when its output does not
  decode.
- **Weight.** All calls in one multicall request share the weight limit that a direct call gets alone. So a multicall
  request can run out of weight where each of its calls fits as a direct call, whatever the limit is, and no fixed
  number of calls is guaranteed to fit. On weight exhaustion, the request fails as a whole, or each of its calls that
  ran out of weight fails without return data.
- **Size.** pallet-revive limits the call data and the return data of every contract call to 128 KiB. A multicall
  request whose input or output exceeds this limit fails as a whole.
