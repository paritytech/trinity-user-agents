use truapi::latest::HonourDirection;

use super::{HonourPallet, HonourRuntime, PointInfo, decode_point, point_context, subject_context};
use crate::runtime::statement_allowance::extension::Metadata;

/// People metadata with the `Honour` pallet from before individuality-community
/// PR 257.
const PEOPLE_METADATA: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-v2-metadata-v16.scale");

/// People metadata from before the runtime gained the `Honour` pallet.
const PEOPLE_METADATA_WITHOUT_HONOUR: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-v2-metadata.scale");

/// A runtime from before individuality-community PR 257 stores every point as
/// a vote and has no `clear`. Reading it as the later layout fails every vote.
#[test]
fn runtime_before_clear_detection() {
	let metadata = Metadata::decode(PEOPLE_METADATA).unwrap();

	assert_eq!(
		HonourPallet::read(&metadata),
		Some(HonourPallet { runtime: HonourRuntime::WithoutClear, point_freeze: 86_400 }),
	);
}

#[test]
fn runtime_without_honour_pallet_detection() {
	let metadata = Metadata::decode(PEOPLE_METADATA_WITHOUT_HONOUR).unwrap();

	assert_eq!(HonourPallet::read(&metadata), None);
}

/// The pallet derives aliases in these contexts, so with a different one the
/// user's aliases differ from the chain's. The vectors come from the
/// pallet's own `context::subject` and `context::point`.
#[test]
fn pallet_alias_contexts() {
	let hex = |bytes: [u8; 32]| hex::encode(bytes);

	assert_eq!(
		hex(subject_context(&[1; 32])),
		"eb5adb96e9dda844f7585424f518ea5156ff2f1598d22e80c4b4a6225eddc05a",
	);
	assert_eq!(
		hex(point_context(0)),
		"28f39e1fba0afb804589dc68b2b7d71e65df25de1f41f099da9bf98c2282e72e",
	);
	assert_eq!(
		hex(point_context(255)),
		"dea9127dae5a3a83b91f30371b9534e8bf7e48d64ac8a0c27ea269854490b49f",
	);
}

fn stored_vote() -> Vec<u8> {
	[[2; 32].as_slice(), &[3; 32], &[1], &7u64.to_le_bytes()].concat()
}

fn down_vote() -> PointInfo {
	PointInfo::Vote {
		subject: [2; 32],
		subject_alias: [3; 32],
		direction: HonourDirection::Down,
		last_used_at: 7,
	}
}

/// A runtime without `clear` stores every point as the pallet's `PointInfo`
/// struct, whose second direction variant takes from the score.
#[test]
fn point_decoding_without_clear() {
	assert_eq!(decode_point(HonourRuntime::WithoutClear, &stored_vote()).unwrap(), down_vote());
}

/// A runtime with `clear` stores the `PointInfo` enum, whose first variant is
/// the same vote and second a cleared point.
#[test]
fn point_decoding_with_clear() {
	let active = [&[0][..], &stored_vote()].concat();
	let cleared = [&[1][..], &9u64.to_le_bytes()].concat();

	assert_eq!(decode_point(HonourRuntime::WithClear, &active).unwrap(), down_vote());
	assert_eq!(
		decode_point(HonourRuntime::WithClear, &cleared).unwrap(),
		PointInfo::Cleared { cleared_at: 9 },
	);
}

/// A runtime that appends a field to a point would otherwise decode into a
/// wrong vote without an error.
#[test]
fn point_with_trailing_bytes_rejection() {
	let longer = [&stored_vote()[..], &[0]].concat();

	assert!(decode_point(HonourRuntime::WithoutClear, &longer).is_err());
}
