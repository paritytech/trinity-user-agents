//! JAMNP-S helpers for hosts that implement `JamPeerTransport`.
//!
//! Peer access is a runtime permission, not a manifest capability: before a
//! `dial` connects, the host requires
//! [`RemotePermission::JamPeers`](truapi::latest::RemotePermission::JamPeers)
//! for the requested genesis, reading the product's stored decision, prompting
//! when it is undetermined and persisting the answer per product and genesis.
//! Anything short of a grant answers
//! [`NotGranted`](crate::v01::HostJamPeerTransportDialError::NotGranted).
//!
//! The host also owns the transport: native QUIC builds the JAMNP-S ALPN from
//! the first four genesis bytes ([`alpn`]) and pins the guest-named Ed25519
//! identity. WebTransport uses HTTP/3 and a guest-named P-256 identity.
//! Neither authenticates chain membership. The host frames messages and
//! enforces the `JAM_PEER_TRANSPORT_MAX_*` caps from `truapi::latest`.
//!
//! Native product runtimes serve `JamPeerTransport` themselves over JAMNP-S
//! QUIC, one endpoint per product connection. The browser core keeps the
//! trait's `NotGranted` defaults: its JavaScript session answers trait 111
//! over WebTransport before frames reach the core.

use core::fmt;

#[cfg(not(target_arch = "wasm32"))]
mod peer_id;
#[cfg(not(target_arch = "wasm32"))]
mod quic;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod session;
#[cfg(not(target_arch = "wasm32"))]
mod tls;

/// JAMNP-S ALPN prefix; the suffix is the first eight hex nibbles of the genesis
/// header hash.
pub const ALPN_PREFIX: &str = "jamnp-s/1/";

/// Host-private, non-SCALE key for the completed 0.33 permission migration.
/// It belongs to the same store as the permission keys it fences.
#[cfg(not(target_arch = "wasm32"))]
pub const PERMISSION_MIGRATION_KEY: &[u8] = b"jam-peers-permission-tags/v033";

/// Whether a raw core-storage key uses the pre-migration remote permission tag.
///
/// The old prototype used tag 5 for `JamPeers`; 0.33 uses it for `BalanceAccess`.
/// Before the migration marker exists, both shapes must be discarded without
/// ever decoding the request as a current permission.
#[cfg(not(target_arch = "wasm32"))]
pub fn is_retired_permission_key(encoded: &[u8]) -> bool {
    use parity_scale_codec::{Compact, Decode};

    let Some((&2, mut rest)) = encoded.split_first() else {
        return false;
    };
    let Ok(Compact(scope_len)) = Compact::<u32>::decode(&mut rest) else {
        return false;
    };
    matches!(rest.get(scope_len as usize..), Some([1, 5, ..]))
}

/// A genesis spelling other than 32 bytes of lowercase hex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("JAM genesis must be 32 bytes of lowercase hex")]
pub struct InvalidGenesis;

/// The JAMNP-S ALPN protocol id for `genesis`:
/// `jamnp-s/1/<first 8 hex nibbles of the genesis header hash>`.
/// This protocol selector is not a cryptographic chain-membership proof.
pub fn alpn(genesis: &[u8; 32]) -> String {
    let mut alpn = String::with_capacity(ALPN_PREFIX.len() + 8);
    alpn.push_str(ALPN_PREFIX);
    for byte in &genesis[..4] {
        use fmt::Write as _;
        write!(alpn, "{byte:02x}").expect("String never fails to write");
    }
    alpn
}

/// Parse a genesis header hash: exactly 64 lowercase hex digits, with or
/// without a `0x` prefix. Uppercase is refused so one hash has one spelling.
pub fn parse_genesis(text: &str) -> Result<[u8; 32], InvalidGenesis> {
    let hex = text.strip_prefix("0x").unwrap_or(text);
    if hex.len() != 64 {
        return Err(InvalidGenesis);
    }
    let mut genesis = [0u8; 32];
    for (index, pair) in hex.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let nibble = |byte: u8| match byte {
            b'0'..=b'9' => Ok(byte - b'0'),
            b'a'..=b'f' => Ok(byte - b'a' + 10),
            _ => Err(InvalidGenesis),
        };
        genesis[index] = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Ok(genesis)
}
