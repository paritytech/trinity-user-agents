//! What a signing host keeps about the pairing hosts of one wallet: when each
//! paired, and which keys it no longer serves.
//!
//! Whoever copies a pairing host's session holds every key it carries, so only
//! the signing host can end a copy. It ends every pairing
//! [`SESSION_LIFETIME_SECS`] after it began, however often its keys changed,
//! and refuses keys it replaced or revoked. Kept in
//! [`CoreStorageKey::PairedPeers`], beside the wallet's other core records.
//! A host that clears the slot while the wallet stays signed in forgets which
//! keys are refused. Pairing again on refused keys serves them again, which
//! takes the user approving that pairing.
//!
//! [`CoreStorageKey::PairedPeers`]: crate::platform::CoreStorageKey::PairedPeers

use parity_scale_codec::{Decode, DecodeAll, Encode};

use truapi::latest::GenericError;

use super::PairedSsoPeer;
use crate::{
	host_internal::sso_messages::RotateSessionRequest,
	host_logic::session_times::{KEY_ROTATION_INTERVAL_SECS, SESSION_LIFETIME_SECS},
};

/// Least time between two changes of one pairing's keys. Each change
/// registers a statement allowance for its new keys, so this bounds what a
/// copy of the session can spend by changing keys. A pairing host changes
/// them once a day; half of that leaves room for the two devices' clocks.
pub const MIN_KEY_CHANGE_INTERVAL_SECS: u64 = KEY_ROTATION_INTERVAL_SECS / 2;

/// Most refused key changes the records keep. A copy of a session can send
/// changes without end, and each one refused is kept until its request
/// expires.
const MAX_REFUSED_CHANGES: usize = 64;

/// The pairing hosts one wallet serves, and the keys it stopped serving.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct PeerRecords {
	/// Unix seconds when these records began. Keys paired before then are
	/// unknown to them, and count as paired then, so every pairing ends
	/// [`SESSION_LIFETIME_SECS`] after it began or after the records did.
	kept_since: u64,
	/// Keys this wallet serves.
	live: Vec<LivePeer>,
	/// Keys this wallet no longer serves, kept until their pairing would have
	/// ended anyway.
	retired: Vec<RetiredPeer>,
	/// Key changes refused, kept until their request expires.
	refused: Vec<RefusedChange>,
}

/// Keys a wallet serves.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct LivePeer {
	/// The pairing host's current keys.
	peer: PairedSsoPeer,
	/// Unix seconds when the pairing began, before any key change.
	paired_at: u64,
	/// The key change that made these keys, which the pairing host may ask
	/// for again on the keys it replaced.
	replaced: Option<Replacement>,
}

/// A key change a signing host served.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct Replacement {
	/// The keys the change replaced.
	pub peer: PairedSsoPeer,
	/// Statement request id the change arrived under, which a resend repeats.
	pub request_id: String,
	/// Unix seconds when the change was served.
	pub at: u64,
}

/// Whether the change sent under `request_id`, asking for `request`, is the
/// one sent under `change_request_id` that made `current`'s keys. A key
/// change's request id is its message id, which a pairing host also sends it
/// under as the statement request id, so both transports name it the same
/// way.
pub fn is_same_change(
	change_request_id: &str,
	current: PairedSsoPeer,
	request_id: &str,
	request: &RotateSessionRequest,
) -> bool {
	request_id == change_request_id &&
		request.statement_account_id == current.statement_account_id &&
		request.encryption_public_key == current.encryption_public_key
}

/// Keys a wallet no longer serves.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
struct RetiredPeer {
	peer: PairedSsoPeer,
	/// Unix seconds when the pairing these keys belonged to began.
	paired_at: u64,
	/// Why the wallet stopped serving them.
	ended: PairingEnd,
}

/// A key change a signing host refused. The pairing host gives a refused
/// change up, so the same request delivered again is refused too, even once
/// it could be served.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
struct RefusedChange {
	/// The keys the change would have replaced.
	peer: PairedSsoPeer,
	/// Statement request id the change arrived under.
	request_id: String,
	/// Unix seconds when its request expires.
	until: u64,
}

/// Why a wallet no longer serves a pairing host's keys.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum PairingEnd {
	/// Either side ended the pairing.
	#[codec(index = 0)]
	Revoked,
	/// The pairing reached [`SESSION_LIFETIME_SECS`].
	#[codec(index = 1)]
	Expired,
	/// A key change moved the pairing to `by`.
	#[codec(index = 2)]
	Replaced {
		/// The keys the pairing moved to.
		by: PairedSsoPeer,
		/// Statement request id of the change that moved it.
		request_id: String,
	},
}

/// Whether a wallet serves a pairing host's keys.
#[derive(Debug, PartialEq, Eq)]
pub enum Standing {
	/// It serves them.
	Serve(LivePeer),
	/// It no longer does.
	Ended(PairingEnd),
}

/// Why a key change cannot be served.
#[derive(Debug, PartialEq, Eq, derive_more::Display)]
#[must_use]
pub enum RotationRefusal {
	/// Another change of these keys was served first.
	#[display("another change of these keys was served first")]
	Replaced,
	/// The pairing on these keys has ended.
	#[display("pairing has ended")]
	PairingEnded,
	/// The new keys' statement account is the old keys' or already belongs
	/// to a pairing, live or ended.
	#[display("new keys are already known")]
	NewKeysKnown,
	/// A change made these keys less than [`MIN_KEY_CHANGE_INTERVAL_SECS`] ago.
	#[display("these keys changed too recently")]
	TooSoon,
	/// The same change was refused before.
	#[display("this change was refused before")]
	RefusedBefore,
}

/// Whether a key change still has to be recorded.
#[derive(Debug, PartialEq, Eq)]
pub enum RotationCheck {
	/// It is new.
	New,
	/// The same change, from the same request to the same keys, is recorded
	/// already, so it gets the same answer again.
	Recorded,
}

/// Why the peer records could not be used.
#[derive(Debug, derive_more::Display)]
#[must_use]
pub enum PeerRecordsError {
	/// Storage failed to read or store them; asking again may succeed.
	#[display("paired peer records could not be read or stored: {}", _0.reason)]
	Storage(GenericError),
	/// A newer core wrote them in a layout this core cannot read. Nothing is
	/// served until that core is back, rather than serving keys whose
	/// standing is unknown.
	#[display("paired peer records were written by a newer core")]
	Unreadable,
}

/// The stored form of [`PeerRecords`].
#[derive(Encode, Decode)]
enum VersionedPeerRecords {
	#[codec(index = 0)]
	V1(PeerRecords),
}

impl LivePeer {
	/// The pairing host's keys.
	pub fn peer(&self) -> PairedSsoPeer {
		self.peer
	}

	/// The key change that made these keys, which may be asked for again.
	pub fn replaced(&self) -> Option<&Replacement> {
		self.replaced.as_ref()
	}

	/// Whether the pairing has reached [`SESSION_LIFETIME_SECS`] at `now`.
	pub fn is_expired(&self, now: u64) -> bool {
		now.saturating_sub(self.paired_at) >= SESSION_LIFETIME_SECS
	}
}

impl PeerRecords {
	/// Records that begin at `now`, holding nothing.
	pub fn new(now: u64) -> Self {
		Self { kept_since: now, live: Vec::new(), retired: Vec::new(), refused: Vec::new() }
	}

	/// The records in `stored`, the slot's value; new ones beginning at `now`
	/// when there is none.
	pub fn from_stored(stored: Option<&[u8]>, now: u64) -> Result<Self, PeerRecordsError> {
		let Some(mut blob) = stored else {
			return Ok(Self::new(now));
		};
		let VersionedPeerRecords::V1(records) = VersionedPeerRecords::decode_all(&mut blob)
			.map_err(|_| PeerRecordsError::Unreadable)?;
		Ok(records)
	}

	/// The slot's value for these records.
	pub fn to_stored(&self) -> Vec<u8> {
		VersionedPeerRecords::V1(self.clone()).encode()
	}

	/// `peer` paired at `now`.
	pub fn paired(&mut self, peer: PairedSsoPeer, now: u64) -> LivePeer {
		self.forget(peer);
		let live = LivePeer { peer, paired_at: now, replaced: None };
		self.live.push(live.clone());
		live
	}

	/// `peer` paired at `now` through a handshake the host ran itself: `None`
	/// when its keys are served, or why their pairing ended. Keys these
	/// records serve already keep the pairing they have.
	pub fn recorded(&mut self, peer: PairedSsoPeer, now: u64) -> Option<PairingEnd> {
		if !self.is_live(peer) && !self.retired.iter().any(|retired| retired.peer == peer) {
			self.live.push(LivePeer { peer, paired_at: now, replaced: None });
		}
		match self.standing(peer, now) {
			Standing::Serve(_) => None,
			Standing::Ended(ended) => Some(ended),
		}
	}

	/// Whether `peer` is served at `now`. Keys these records do not know were
	/// paired before they began, and count as paired when they began.
	pub fn standing(&self, peer: PairedSsoPeer, now: u64) -> Standing {
		if let Some(retired) = self.retired.iter().find(|retired| retired.peer == peer) {
			return Standing::Ended(retired.ended.clone());
		}
		let live = self.live_or_unknown(peer);
		if live.is_expired(now) {
			return Standing::Ended(PairingEnd::Expired);
		}
		Standing::Serve(live)
	}

	/// Stop serving `peer`, for `ended`. Keys these records do not know are
	/// retired as paired when the records began.
	pub fn retire(&mut self, peer: PairedSsoPeer, ended: PairingEnd) {
		if self.retired.iter().any(|retired| retired.peer == peer) {
			return;
		}
		let paired_at = self.live_or_unknown(peer).paired_at;
		self.live.retain(|live| live.peer != peer);
		self.retired.push(RetiredPeer { peer, paired_at, ended });
	}

	/// Revoke the pairing `peer`'s keys belong to, on the keys its changes
	/// moved it to, and return those keys; none when it had ended already.
	pub fn revoke(&mut self, peer: PairedSsoPeer) -> Option<PairedSsoPeer> {
		let current = self.current_keys(peer)?;
		self.retire(current, PairingEnd::Revoked);
		Some(current)
	}

	/// Refuse the change of `old` sent under `request_id` whenever it is
	/// delivered again, until `until`.
	pub fn refuse(&mut self, old: PairedSsoPeer, request_id: &str, until: u64) {
		if self.was_refused(old, request_id) {
			return;
		}
		if self.refused.len() >= MAX_REFUSED_CHANGES {
			self.refused.remove(0);
		}
		self.refused.push(RefusedChange { peer: old, request_id: request_id.to_string(), until });
	}

	/// Whether `old` can move to `new`, as the change sent under `request_id`
	/// asks, at `now`, without changing anything.
	pub fn check_rotation(
		&self,
		old: PairedSsoPeer,
		new: PairedSsoPeer,
		request_id: &str,
		now: u64,
	) -> Result<RotationCheck, RotationRefusal> {
		if let Some(retired) = self.retired.iter().find(|retired| retired.peer == old) {
			return match &retired.ended {
				PairingEnd::Replaced { by, request_id: recorded }
					if *by == new && recorded == request_id =>
				{
					Ok(RotationCheck::Recorded)
				},
				PairingEnd::Replaced { .. } => Err(RotationRefusal::Replaced),
				PairingEnd::Revoked | PairingEnd::Expired => Err(RotationRefusal::PairingEnded),
			};
		}
		if self.was_refused(old, request_id) {
			return Err(RotationRefusal::RefusedBefore);
		}
		let live = self.live_or_unknown(old);
		if live.is_expired(now) {
			return Err(RotationRefusal::PairingEnded);
		}
		if live.replaced.as_ref().is_some_and(|replaced| {
			now.saturating_sub(replaced.at) < MIN_KEY_CHANGE_INTERVAL_SECS
		}) {
			return Err(RotationRefusal::TooSoon);
		}
		let account = new.statement_account_id;
		if account == old.statement_account_id ||
			self.live.iter().any(|live| live.peer.statement_account_id == account) ||
			self.retired.iter().any(|retired| retired.peer.statement_account_id == account)
		{
			return Err(RotationRefusal::NewKeysKnown);
		}
		Ok(RotationCheck::New)
	}

	/// Move the pairing on `old` to `new`, as the change sent under
	/// `request_id` asks, keeping when the pairing began. The same change
	/// recorded before is left as it is.
	pub fn rotate(
		&mut self,
		old: PairedSsoPeer,
		new: PairedSsoPeer,
		request_id: &str,
		now: u64,
	) -> Result<RotationCheck, RotationRefusal> {
		if self.check_rotation(old, new, request_id, now)? == RotationCheck::Recorded {
			return Ok(RotationCheck::Recorded);
		}
		let Standing::Serve(live) = self.standing(old, now) else {
			return Err(RotationRefusal::PairingEnded);
		};
		self.retire(old, PairingEnd::Replaced { by: new, request_id: request_id.to_string() });
		self.live.push(LivePeer {
			peer: new,
			paired_at: live.paired_at,
			replaced: Some(Replacement { peer: old, request_id: request_id.to_string(), at: now }),
		});
		Ok(RotationCheck::New)
	}

	/// The change that moved a pairing still served at `now` onto `peer`'s
	/// keys, without recording `peer` when these records do not know it.
	pub fn replacement(&self, peer: PairedSsoPeer, now: u64) -> Option<&Replacement> {
		self.live
			.iter()
			.find(|live| live.peer == peer && !live.is_expired(now))
			.and_then(LivePeer::replaced)
	}

	/// Whether any live pairing is on `peer`'s keys.
	pub fn is_live(&self, peer: PairedSsoPeer) -> bool {
		self.live.iter().any(|live| live.peer == peer)
	}

	/// The keys `peer`'s pairing was on before, newest first, as far back as
	/// these records still hold them.
	pub fn replaced_keys(&self, peer: PairedSsoPeer) -> Vec<PairedSsoPeer> {
		let mut replaced = Vec::new();
		let mut current = peer;
		while let Some(previous) = self.retired.iter().find(
			|retired| matches!(&retired.ended, PairingEnd::Replaced { by, .. } if *by == current),
		) {
			if replaced.contains(&previous.peer) {
				break;
			}
			replaced.push(previous.peer);
			current = previous.peer;
		}
		replaced
	}

	/// The keys the pairing on `peer` is on now, after the changes that
	/// replaced `peer`; none once it ended.
	fn current_keys(&self, peer: PairedSsoPeer) -> Option<PairedSsoPeer> {
		let mut current = peer;
		// Each step leaves one retired entry behind, so a longer walk has met
		// one twice.
		for _ in 0..=self.retired.len() {
			let Some(retired) = self.retired.iter().find(|retired| retired.peer == current) else {
				return Some(current);
			};
			let PairingEnd::Replaced { by, .. } = &retired.ended else {
				return None;
			};
			current = *by;
		}
		None
	}

	fn was_refused(&self, old: PairedSsoPeer, request_id: &str) -> bool {
		self.refused
			.iter()
			.any(|refused| refused.peer == old && refused.request_id == request_id)
	}

	/// `peer`'s live pairing, or for keys these records do not know, one that
	/// began when the records did.
	fn live_or_unknown(&self, peer: PairedSsoPeer) -> LivePeer {
		self.live
			.iter()
			.find(|live| live.peer == peer)
			.cloned()
			.unwrap_or(LivePeer { peer, paired_at: self.kept_since, replaced: None })
	}

	/// Retire the live pairings that reached their lifetime by `now`, drop
	/// the retired keys whose pairing would have ended by then anyway, once
	/// keys these records do not know have expired too, so a dropped key
	/// cannot pass for one paired before the records began, and drop the
	/// refused changes whose request expired.
	pub fn prune(&mut self, now: u64) {
		let expired: Vec<PairedSsoPeer> = self
			.live
			.iter()
			.filter(|live| live.is_expired(now))
			.map(|live| live.peer)
			.collect();
		for peer in expired {
			self.retire(peer, PairingEnd::Expired);
		}
		let kept_since = self.kept_since;
		self.retired.retain(|retired| {
			now.saturating_sub(retired.paired_at.max(kept_since)) < SESSION_LIFETIME_SECS
		});
		self.refused.retain(|refused| refused.until > now);
	}

	/// Forget everything about `peer`'s keys.
	fn forget(&mut self, peer: PairedSsoPeer) {
		self.live.retain(|live| live.peer != peer);
		self.retired.retain(|retired| retired.peer != peer);
	}
}

#[cfg(test)]
mod tests;
