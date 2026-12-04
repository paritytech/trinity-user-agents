use super::*;

const PAIRED_AT: u64 = 1_800_000_000;
const DAY: u64 = 24 * 60 * 60;

fn peer(byte: u8) -> PairedSsoPeer {
	PairedSsoPeer { statement_account_id: [byte; 32], encryption_public_key: [byte; 32] }
}

/// Whether `records` serve `peer` at `now`, as the variant name.
fn served(records: &mut PeerRecords, peer: PairedSsoPeer, now: u64) -> Result<(), PairingEnd> {
	match records.standing(peer, now) {
		Standing::Serve(_) => Ok(()),
		Standing::Ended(ended) => Err(ended),
	}
}

#[test]
fn a_pairing_that_changes_keys_every_day_still_ends_thirty_days_after_it_began() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);
	for day in 1..30 {
		let at = PAIRED_AT + u64::from(day) * DAY;
		records
			.rotate(peer(day), peer(day + 1), &format!("rotate-{day}"), at)
			.expect("a served pairing changes keys");
	}

	assert_eq!(
		[
			served(&mut records, peer(30), PAIRED_AT + SESSION_LIFETIME_SECS - 1),
			served(&mut records, peer(30), PAIRED_AT + SESSION_LIFETIME_SECS),
			served(&mut records, peer(30), PAIRED_AT + SESSION_LIFETIME_SECS + 1),
		],
		[Ok(()), Err(PairingEnd::Expired), Err(PairingEnd::Expired)]
	);
}

/// Keys a change replaced are refused, so a copy of the session taken before
/// the change is cut off, and a second change of them is the copy's or the
/// real host's lost race.
#[test]
fn replaced_keys_are_refused_and_cannot_change_again() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);
	records.rotate(peer(1), peer(2), "rotate-1", PAIRED_AT + DAY).unwrap();

	assert_eq!(
		(
			served(&mut records, peer(1), PAIRED_AT + DAY),
			records.rotate(peer(1), peer(3), "rotate-2", PAIRED_AT + DAY),
			served(&mut records, peer(2), PAIRED_AT + DAY),
		),
		(
			Err(PairingEnd::Replaced { by: peer(2), request_id: "rotate-1".to_string() }),
			Err(RotationRefusal::Replaced),
			Ok(()),
		)
	);
}

#[test]
fn revoked_keys_are_refused_and_cannot_change() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);
	records.retire(peer(1), PairingEnd::Revoked);

	assert_eq!(
		(
			served(&mut records, peer(1), PAIRED_AT),
			records.rotate(peer(1), peer(2), "rotate-1", PAIRED_AT),
		),
		(Err(PairingEnd::Revoked), Err(RotationRefusal::PairingEnded))
	);
}

/// A change to keys the wallet already knows would revive retired keys or
/// merge two pairings.
#[test]
fn a_change_to_known_keys_is_refused() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);
	records.paired(peer(2), PAIRED_AT);

	assert_eq!(
		records.rotate(peer(1), peer(2), "rotate-1", PAIRED_AT),
		Err(RotationRefusal::NewKeysKnown)
	);
}

/// Keys paired before these records began stay served, and their pairing
/// counts from when they are first seen.
#[test]
fn keys_seen_for_the_first_time_are_served_from_then_on() {
	let mut records = PeerRecords::new(PAIRED_AT);

	assert_eq!(
		[
			served(&mut records, peer(1), PAIRED_AT),
			served(&mut records, peer(1), PAIRED_AT + SESSION_LIFETIME_SECS - 1),
			served(&mut records, peer(1), PAIRED_AT + SESSION_LIFETIME_SECS),
		],
		[Ok(()), Ok(()), Err(PairingEnd::Expired)]
	);
}

/// A retired key is kept only while its pairing could still be served, which
/// bounds the records.
#[test]
fn retired_keys_are_dropped_once_their_pairing_would_have_ended() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);
	records.retire(peer(1), PairingEnd::Revoked);

	records.prune(PAIRED_AT + SESSION_LIFETIME_SECS - 1);
	let kept = records.clone();
	records.prune(PAIRED_AT + SESSION_LIFETIME_SECS);

	assert_eq!((kept.retired.len(), records.retired.len()), (1, 0));
}

#[test]
fn records_survive_storage_and_an_unreadable_value_is_an_error() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);
	records.rotate(peer(1), peer(2), "rotate-1", PAIRED_AT + DAY).unwrap();
	let mut newer_version = records.to_stored();
	newer_version[0] = 1;

	assert_eq!(
		(
			PeerRecords::from_stored(Some(&records.to_stored()), PAIRED_AT + DAY).ok(),
			PeerRecords::from_stored(None, PAIRED_AT + DAY).ok(),
			matches!(
				PeerRecords::from_stored(Some(&newer_version), PAIRED_AT + DAY),
				Err(PeerRecordsError::Unreadable)
			),
		),
		(Some(records), Some(PeerRecords::new(PAIRED_AT + DAY)), true)
	);
}

/// Once a pairing from when the records began would have ended, keys they do
/// not know cannot be older pairings, so they are refused, which also keeps an
/// expired key that was dropped from being served as new.
#[test]
fn unknown_keys_are_refused_once_no_older_pairing_could_be_served() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);
	let ended = PAIRED_AT + SESSION_LIFETIME_SECS;
	let expired = served(&mut records, peer(1), ended);
	records.prune(ended);

	assert_eq!(
		[expired, served(&mut records, peer(1), ended), served(&mut records, peer(2), ended)],
		[Err(PairingEnd::Expired), Err(PairingEnd::Expired), Err(PairingEnd::Expired)]
	);
}

/// A change delivered again after it was recorded gets the same answer
/// instead of a refusal that would sign its pairing host out.
#[test]
fn the_same_change_recorded_again_changes_nothing() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);
	records.rotate(peer(1), peer(2), "rotate-1", PAIRED_AT + DAY).unwrap();
	let recorded = records.clone();

	assert_eq!(
		(
			records.rotate(peer(1), peer(2), "rotate-1", PAIRED_AT + DAY),
			records == recorded,
			records.rotate(peer(1), peer(3), "rotate-1", PAIRED_AT + DAY),
		),
		(Ok(RotationCheck::Recorded), true, Err(RotationRefusal::Replaced))
	);
}

/// Pairings whose host vanished without a word leave the records once they
/// would have ended, so the records do not grow without bound.
#[test]
fn pairings_past_their_lifetime_leave_the_records() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);

	let ended = PAIRED_AT + SESSION_LIFETIME_SECS;
	records.prune(ended);

	assert_eq!(
		(records.live.len(), records.retired.len(), served(&mut records, peer(1), ended)),
		(0, 0, Err(PairingEnd::Expired))
	);
}

/// Every key a pairing moved away from is still told it is disconnected,
/// however many changes ago.
#[test]
fn a_pairing_knows_every_key_it_moved_away_from() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);
	records.rotate(peer(1), peer(2), "rotate-1", PAIRED_AT + DAY).unwrap();
	records.rotate(peer(2), peer(3), "rotate-2", PAIRED_AT + 2 * DAY).unwrap();

	assert_eq!(records.replaced_keys(peer(3)), vec![peer(2), peer(1)]);
}

/// Looking up which change made a session's keys answers only for the
/// pairing that change moved, and never records keys it does not know, so
/// another wallet's transport cannot plant a pairing in these records.
#[test]
fn the_change_that_made_keys_is_found_without_recording_unknown_keys() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);
	records.rotate(peer(1), peer(2), "rotate-1", PAIRED_AT + DAY).unwrap();

	assert_eq!(
		(
			records.replacement(peer(2), PAIRED_AT + DAY).cloned(),
			records.replacement(peer(2), PAIRED_AT + SESSION_LIFETIME_SECS).cloned(),
			records.replacement(peer(9), PAIRED_AT + DAY).cloned(),
			records.is_live(peer(9)),
		),
		(
			Some(Replacement { peer: peer(1), request_id: "rotate-1".to_string() }),
			None,
			None,
			false,
		)
	);
}

/// Recording a pairing the host made itself never extends one already served
/// or revives keys whose pairing ended, so calling it again for a stored host
/// cannot keep a pairing past its lifetime, and keys past it are reported as
/// ended rather than served.
#[test]
fn recording_a_pairing_leaves_known_keys_as_they_are() {
	let mut records = PeerRecords::new(PAIRED_AT);
	records.paired(peer(1), PAIRED_AT);
	records.paired(peer(2), PAIRED_AT);
	records.retire(peer(2), PairingEnd::Revoked);
	records.paired(peer(4), PAIRED_AT - SESSION_LIFETIME_SECS);

	assert_eq!(
		(
			records.recorded(peer(1), PAIRED_AT + DAY),
			records.recorded(peer(2), PAIRED_AT + DAY),
			records.recorded(peer(3), PAIRED_AT + DAY),
			records.recorded(peer(4), PAIRED_AT + DAY),
			served(&mut records, peer(1), PAIRED_AT + SESSION_LIFETIME_SECS),
			served(&mut records, peer(3), PAIRED_AT + SESSION_LIFETIME_SECS),
			records.is_live(peer(2)),
		),
		(
			None,
			Some(PairingEnd::Revoked),
			None,
			Some(PairingEnd::Expired),
			Err(PairingEnd::Expired),
			Ok(()),
			false,
		),
	);
}
