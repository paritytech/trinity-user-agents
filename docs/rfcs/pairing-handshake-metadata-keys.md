---
title: "Pairing handshake metadata keys"
owner: "@pgherveou"
status: draft
---

# RFC — Pairing handshake metadata keys

## Summary

Pairing moves into the Rust core for every host. iOS and Android pair through one paired hosts service in the core, and delete their own handshake, SSO transport and paired host records. The core versions pairing codes with the same approach we use for TrUAPI requests. It converts every version to the newest and answers in the version of the pairing code.

## Goals

1. **One implementation.** The core pairs, serves and unpairs. iOS and Android keep no handshake, SSO transport or paired host records of their own.
2. **Versions handled in one place.** A pairing code and its answer are versioned envelopes, like a TrUAPI request and its response.

## Motivation

A pairing code carries the two public keys of the pairing host and a list of metadata entries, such as the name and version of the host.

Pairing has three implementations today: one in the Rust core, one in iOS and one in Android.

A pairing code has a version, but each reader handles versions in a different way. iOS reads V1 and V2, and Android and the core read only V2. The core matches on `V2` at each place that uses a pairing code, so a new version means a change at each of those places.

## Approach

### One implementation in the core

The core gets one paired hosts service. It pairs, serves, unpairs and stores the paired hosts. It stores them in a new table of the core SQLite database.

![The pairing host shows a pairing code and the app scans it. The paired hosts service in the Rust core reads the code, asks the user to accept through the app's pairing sheet, gets a statement slot from the app, saves the record, answers the pairing host and serves it.](assets/pairing-handshake-metadata-keys/pairing-flow.svg)

The app scans the pairing code and passes its text to `pair_host`. The core runs every step after that. It calls the app twice: once to show the pairing sheet and once to ask for a statement slot (later RFC will move slot allocation into the core and remove that second call).

```rust
impl HostRuntime<SigningHost> {
    /// Pair with the host behind `deeplink` and start serving it.
    pub async fn pair_host(&self, deeplink: &str) -> Result<PairHostOutcome, PairHostError>;

    /// End a pairing: tell the paired host, stop serving it, forget it.
    pub async fn unpair_host(&self, peer: PairedSsoPeer) -> Result<Unpaired, UnpairHostError>;

    /// The paired hosts of the active wallet, from the core database.
    pub async fn paired_hosts(&self) -> Result<Vec<PairedHost>, DbError>;

    /// Every paired host added or removed, from now on.
    pub fn observe_paired_hosts(&self) -> impl Stream<Item = PairedHostChange>;
}

pub enum UserConfirmationReview {
    // ...
    /// Pair with the host that showed the pairing code.
    /// The app draws its pairing sheet from the host name in the review.
    PairHost(PairHostReview),
}
```

```rust
/// A paired host, as the core stores it.
pub struct PairedHost {
    /// The two keys the session is established and resumed on. Existing type.
    pub peer: PairedSsoPeer,
    /// How the paired host described itself when it paired. Existing type.
    pub metadata: PairingProposalMetadata,
    /// When the pairing was established, in seconds since the Unix epoch.
    pub paired_at: u64,
}

/// A change to the set of paired hosts.
pub enum PairedHostChange {
    Added(PairedHost),
    Removed { peer: PairedSsoPeer, removal: PairedHostRemoval },
}

/// Why a paired host was removed.
pub enum PairedHostRemoval {
    /// The user removed the host on this device.
    UnpairedHere,
    /// The paired host ended the session.
    PeerDisconnected,
}
```

`pair_host` needs a statement slot for the paired host between the pending notice and the answer. Until the core manages the slots, it asks the host for one:

```rust
/// Statement slots for paired hosts, on a host that keeps its own slot table.
#[async_trait::async_trait]
pub trait PairedHostSlots: Send + Sync {
    /// Give the device account of `peer` a statement slot.
    /// `NoFreeSlot` is what the "device limit reached" screen shows.
    async fn allocate(&self, peer: PairedSsoPeer) -> Result<(), PairedHostSlotError>;

    /// The pairing with `peer` ended, from either side.
    async fn release(&self, peer: PairedSsoPeer);
}
```

### Versions

The pairing code and the answer become `versioned_type!` envelopes, like every TrUAPI request and response. [`versioned/chat.rs`](../../rust/crates/truapi/src/versioned/chat.rs) uses the macro the same way for two versions. The core converts a pairing code to the newest version when it reads it, and answers in the version of the pairing code. A version the core does not know fails with `PairingDeeplinkDecodeError::UnsupportedVersion`, so the app can tell the user to update.

### V3

V3 removes the ad-hoc `Custom(String)` key and lets `MetadataKey` gain new keys without a new version. Every entry is one key byte and one string, so a reader skips an entry whose key it does not know. A new key takes the next free index.

```rust
pub mod v3 {
    pub struct Proposal {
        pub device: v2::Device, // The two public keys, as in V2.
        pub metadata: Metadata,
    }

    /// Decodes each entry as one byte and one string, and keeps the
    /// entries whose byte is a key below.
    pub struct Metadata(pub Vec<(MetadataKey, String)>);

    /// Every variant is a unit variant. A key carries no data, and its
    /// string holds the value.
    pub enum MetadataKey {
        HostName = 0,        // name shown on the pairing prompt
        HostVersion = 1,     // version of the host software
        PlatformType = 2,    // operating system or browser name
        PlatformVersion = 3, // operating system or browser version
        Stack = 4,           // id of the Trinity stack the host runs
    }
}
```
