use scale_info::{Registry, TypeInfo, meta_type};
use truapi::latest::HonourDirection;

use super::{
	HonourPallet, HonourRuntime, PointInfo, decode_point, point_context, points_layout,
	subject_context,
};
use crate::runtime::statement_allowance::extension::Metadata;

/// People metadata whose `Honour` pallet has no `clear` call and stores every
/// point as a vote.
const PEOPLE_METADATA: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-v2-metadata-v16.scale");

/// People metadata without the `Honour` pallet.
const PEOPLE_METADATA_WITHOUT_HONOUR: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-v2-metadata.scale");

/// `Honour.Points` value types as runtimes declare them.
mod layouts {
	#![expect(dead_code, reason = "the tests read only the type information")]

	use scale_info::TypeInfo;

	#[derive(TypeInfo)]
	pub enum Direction {
		Honourable,
		Dishonourable,
	}

	/// A runtime without `clear`.
	#[derive(TypeInfo)]
	pub struct Vote {
		subject: [u8; 32],
		subject_alias: [u8; 32],
		direction: Direction,
		last_used_at: u64,
	}

	/// A runtime with `clear`.
	#[derive(TypeInfo)]
	pub enum Point {
		Active {
			subject: [u8; 32],
			subject_alias: [u8; 32],
			direction: Direction,
			last_used_at: u64,
		},
		Cleared {
			cleared_at: u64,
		},
	}

	/// A vote whose subject alias comes before its subject.
	#[derive(TypeInfo)]
	pub struct ReorderedVote {
		subject_alias: [u8; 32],
		subject: [u8; 32],
		direction: Direction,
		last_used_at: u64,
	}

	/// A point whose cleared variant stores another field.
	#[derive(TypeInfo)]
	pub enum RenamedClearPoint {
		Active {
			subject: [u8; 32],
			subject_alias: [u8; 32],
			direction: Direction,
			last_used_at: u64,
		},
		Cleared {
			cleared_in_block: u64,
		},
	}
}

/// The runtime [`points_layout`] finds for `Points` values of type `T`.
fn layout_of<T: TypeInfo + 'static>() -> Option<HonourRuntime> {
	let mut registry = Registry::new();
	let type_id = registry.register_type(&meta_type::<T>()).id;
	points_layout(&registry.into(), type_id)
}

/// A runtime without `clear` stores every point as a vote. Reading it as the
/// enum layout fails every vote.
#[test]
fn runtime_without_clear_detection() {
	let metadata = Metadata::decode(PEOPLE_METADATA).unwrap();

	assert_eq!(
		HonourPallet::read(&metadata),
		Some(HonourPallet { runtime: HonourRuntime::WithoutClear, point_freeze: 86_400 }),
	);
}

#[test]
fn vote_struct_layout_without_clear() {
	assert_eq!(layout_of::<layouts::Vote>(), Some(HonourRuntime::WithoutClear));
}

#[test]
fn point_enum_layout_with_clear() {
	assert_eq!(layout_of::<layouts::Point>(), Some(HonourRuntime::WithClear));
}

/// The decoder reads fields by position, so another layout would decode into
/// wrong votes.
#[test]
fn other_points_layout_rejection() {
	assert_eq!(
		[
			layout_of::<layouts::ReorderedVote>(),
			layout_of::<layouts::RenamedClearPoint>(),
			layout_of::<u64>(),
		],
		[None, None, None],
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
