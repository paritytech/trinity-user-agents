use scale_info::{
	PortableRegistryBuilder, Type, TypeDefArray, TypeDefPrimitive,
	build::{Fields, FieldsBuilder, NamedFields, Variants},
	form::PortableForm,
};
use truapi::latest::HonourDirection;

use super::{
	HonourPallet, HonourRuntime, PointInfo, decode_point, point_context, points_layout,
	subject_context,
};
use crate::{
	runtime::statement_allowance::extension::Metadata,
	test_support::{PEOPLE_METADATA, PEOPLE_METADATA_WITH_CLEAR, PEOPLE_METADATA_WITHOUT_HONOUR},
};

/// `Honour.Points` value types as runtimes declare them.
enum Layout {
	/// A runtime without `clear`.
	Vote,
	/// A runtime with `clear`.
	Point,
	/// A vote whose subject alias comes before its subject.
	AliasFirstVote,
	/// A point whose cleared variant stores another field.
	PointWithOtherClearField,
	/// A vote whose direction lists `Dishonourable` first.
	SwappedDirectionVote,
	/// A primitive `u64`.
	U64,
}

/// The runtime [`points_layout`] finds for `Points` values of `layout`.
fn layout_of(layout: Layout) -> Option<HonourRuntime> {
	let mut builder = PortableRegistryBuilder::new();
	let primitive = |builder: &mut PortableRegistryBuilder, primitive| {
		builder.register_type(Type::new(Default::default(), [], primitive, vec![]))
	};
	let u8_id = primitive(&mut builder, TypeDefPrimitive::U8);
	let u64_id = primitive(&mut builder, TypeDefPrimitive::U64);
	let bytes_id = builder.register_type(Type::new(
		Default::default(),
		[],
		TypeDefArray::new(32, u8_id.into()),
		vec![],
	));
	let path = |ident: &str| scale_info::Path::from_segments_unchecked([ident.to_owned()]);
	let direction = |builder: &mut PortableRegistryBuilder, first: &str, second: &str| {
		builder.register_type(Type::builder_portable().path(path("Direction")).variant(
			Variants::new().variant_unit(first.to_owned(), 0).variant_unit(second.to_owned(), 1),
		))
	};
	let direction_id = direction(&mut builder, "Honourable", "Dishonourable");
	let swapped_direction_id = direction(&mut builder, "Dishonourable", "Honourable");
	let field = |fields: FieldsBuilder<PortableForm, NamedFields>, name: &str, ty: u32| {
		fields.field_portable(|field| field.name(name.to_owned()).ty(ty))
	};
	let vote_fields = |alias_first: bool, direction_id: u32| {
		let fields = Fields::named();
		let fields = if alias_first {
			field(field(fields, "subject_alias", bytes_id), "subject", bytes_id)
		} else {
			field(field(fields, "subject", bytes_id), "subject_alias", bytes_id)
		};
		field(field(fields, "direction", direction_id), "last_used_at", u64_id)
	};
	let point = |cleared_field: &str| {
		Type::builder_portable().path(path("Point")).variant(
			Variants::new()
				.variant("Active".to_owned(), |variant| {
					variant.index(0).fields(vote_fields(false, direction_id))
				})
				.variant("Cleared".to_owned(), |variant| {
					variant.index(1).fields(field(Fields::named(), cleared_field, u64_id))
				}),
		)
	};
	let type_id = match layout {
		Layout::Vote => builder.register_type(
			Type::builder_portable().path(path("Vote")).composite(vote_fields(false, direction_id)),
		),
		Layout::Point => builder.register_type(point("cleared_at")),
		Layout::AliasFirstVote => builder.register_type(
			Type::builder_portable().path(path("Vote")).composite(vote_fields(true, direction_id)),
		),
		Layout::SwappedDirectionVote => builder.register_type(
			Type::builder_portable()
				.path(path("Vote"))
				.composite(vote_fields(false, swapped_direction_id)),
		),
		Layout::PointWithOtherClearField => builder.register_type(point("cleared_in_block")),
		Layout::U64 => u64_id,
	};
	points_layout(&builder.finish(), type_id)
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

/// The runtime's `HonourPointFreezeDuration` is 24 hours.
#[test]
fn runtime_with_clear_detection() {
	let metadata = Metadata::decode(PEOPLE_METADATA_WITH_CLEAR).unwrap();

	assert_eq!(
		HonourPallet::read(&metadata),
		Some(HonourPallet { runtime: HonourRuntime::WithClear, point_freeze: 86_400 }),
	);
}

#[test]
fn vote_struct_layout_without_clear() {
	assert_eq!(layout_of(Layout::Vote), Some(HonourRuntime::WithoutClear));
}

#[test]
fn point_enum_layout_with_clear() {
	assert_eq!(layout_of(Layout::Point), Some(HonourRuntime::WithClear));
}

/// The decoder reads fields by position, so another layout would decode into
/// wrong votes.
#[test]
fn other_points_layout_rejection() {
	assert_eq!(
		[
			layout_of(Layout::AliasFirstVote),
			layout_of(Layout::SwappedDirectionVote),
			layout_of(Layout::PointWithOtherClearField),
			layout_of(Layout::U64),
		],
		[None, None, None, None],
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
		vote_time: 7,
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
		PointInfo::Clear { clear_time: 9 },
	);
}

/// A runtime that appends a field to a point would otherwise decode into a
/// wrong vote without an error.
#[test]
fn point_with_trailing_bytes_rejection() {
	let longer = [&stored_vote()[..], &[0]].concat();
	let longer_active = [&[0][..], &stored_vote(), &[0]].concat();
	let longer_cleared = [&[1][..], &9u64.to_le_bytes(), &[0]].concat();

	assert!(decode_point(HonourRuntime::WithoutClear, &longer).is_err());
	assert!(decode_point(HonourRuntime::WithClear, &longer_active).is_err());
	assert!(decode_point(HonourRuntime::WithClear, &longer_cleared).is_err());
}
