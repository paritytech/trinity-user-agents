//! When a pairing host's paired session began.
//!
//! The times live in their own core storage slot, [`CoreStorageKey::SessionTimes`],
//! and not in the session blob: a core that cannot decode the blob deletes
//! it, and the blob is shared by every tab of a browser host, so a new field
//! there would sign the user out of any tab still running an older core.
//!
//! These times only keep an honest pairing host from using a session past its
//! lifetime. They do not stop whoever copied the session, who can drop or
//! rewrite the slot.
//!
//! [`CoreStorageKey::SessionTimes`]: crate::platform::CoreStorageKey::SessionTimes

use parity_scale_codec::{Decode, DecodeAll, Encode};

use crate::host_logic::session::SsoSessionInfo;

/// Seconds after pairing at which a session ends.
pub const SESSION_LIFETIME_SECS: u64 = 30 * 24 * 60 * 60;

/// Times of the paired session whose statement-store key is `session_key`.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct SessionTimes {
	/// The session's own statement-store public key.
	session_key: [u8; 32],
	/// Unix seconds when the session was paired, or first seen by a core that
	/// keeps these times.
	paired_at: u64,
}

/// The stored form of [`SessionTimes`], so a later layout is a new version
/// that older cores leave alone instead of overwriting.
#[derive(Encode, Decode)]
enum VersionedSessionTimes {
	#[codec(index = 0)]
	V1(SessionTimes),
}

/// The codec index of the newest [`VersionedSessionTimes`] layout this core
/// reads. A stored value whose first byte is above it is a newer core's.
const NEWEST_VERSION: u8 = 0;

/// What the session times slot holds for one session.
#[derive(Debug, PartialEq, Eq)]
pub enum StoredSessionTimes {
	/// The session's own times.
	Current(SessionTimes),
	/// Nothing, another session's times, or a damaged value, which the
	/// session's own replace.
	Replaceable,
	/// A layout newer than this core reads, which it must leave as it is.
	Unreadable,
}

impl SessionTimes {
	/// Times of `session`, paired at `paired_at`, or first seen then by a core
	/// that keeps these times.
	pub fn new(session: &SsoSessionInfo, paired_at: u64) -> Self {
		Self { session_key: session.ss_public_key, paired_at }
	}

	/// What `stored`, the slot's value, holds for `session`.
	pub fn from_stored(stored: Option<&[u8]>, session: &SsoSessionInfo) -> StoredSessionTimes {
		let Some(stored) = stored else {
			return StoredSessionTimes::Replaceable;
		};
		match VersionedSessionTimes::decode_all(&mut &*stored) {
			Ok(VersionedSessionTimes::V1(times)) if times.session_key == session.ss_public_key => {
				StoredSessionTimes::Current(times)
			},
			Ok(VersionedSessionTimes::V1(_)) => StoredSessionTimes::Replaceable,
			Err(_) if stored.first().is_some_and(|&version| version > NEWEST_VERSION) => {
				StoredSessionTimes::Unreadable
			},
			Err(_) => StoredSessionTimes::Replaceable,
		}
	}

	/// The slot's value for these times.
	pub fn to_stored(&self) -> Vec<u8> {
		VersionedSessionTimes::V1(self.clone()).encode()
	}

	/// Whether the session has outlived [`SESSION_LIFETIME_SECS`] at `now`.
	pub fn is_expired(&self, now: u64) -> bool {
		now.saturating_sub(self.paired_at) >= SESSION_LIFETIME_SECS
	}
}

#[cfg(test)]
mod tests;
