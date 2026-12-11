use super::*;
use crate::ProductId;

/// A face a real product ships, kept here as well as in the iOS host so the
/// reader is measured against the protocol shape rather than against what
/// this code happens to accept. One is enough for that, and the hosts keep
/// the rest of the conformance set.
#[test]
fn reads_the_card_faces_the_hosts_conform_to() {
	let json = std::fs::read_to_string(format!(
		"{}/tests/fixtures/pocket_faces/devicehood.json",
		env!("CARGO_MANIFEST_DIR")
	))
	.expect("fixture");

	let node = parse_renderer_node_json(json).expect("devicehood must read as a renderer tree");

	std::assert_matches!(node, latest::RendererNode::Column { .. });
}

/// Face files spell an inline image's bytes as the generated client does, a
/// `0x` hex string, so a face written by hand and one written by the SDK read alike.
#[test]
fn reads_an_inline_image_from_hex() {
	let image = |value: &str| {
		format!(
			r#"{{"tag":"Image","value":{{"modifiers":[],"props":{{"source":{{"tag":"Inline","value":"{value}"}}}}}}}}"#
		)
	};

	assert_eq!(
		parse_renderer_node_json(image("0x89504e470d0a1a0a")).expect("hex reads"),
		latest::RendererNode::Image {
			modifiers: Vec::new(),
			props: latest::ImageProps {
				source: latest::ImageSource::Inline(b"\x89PNG\r\n\x1a\n".to_vec()),
				fit: None,
			},
		}
	);
	assert!(parse_renderer_node_json(image("not hex")).is_err());
	assert!(parse_renderer_node_json(image("89504e47")).is_err());
}

/// A face file reaches every host through this reader, so a refused inline
/// image is emptied here once, and still takes its place as empty space.
#[test]
fn a_face_file_reads_with_refused_inline_image_bytes_emptied() {
	let svg = "0x3c7376672f3e";
	let json = format!(
		r#"{{"tag":"Image","value":{{"modifiers":[],"props":{{"source":{{"tag":"Inline","value":"{svg}"}}}}}}}}"#
	);

	assert_eq!(
		parse_renderer_node_json(json).expect("the face reads"),
		latest::RendererNode::Image {
			modifiers: Vec::new(),
			props: latest::ImageProps {
				source: latest::ImageSource::Inline(Vec::new()),
				fit: None
			},
		}
	);
}

/// `depth` boxes around an empty node, three brackets per box.
fn nested_boxes(depth: usize) -> String {
	let mut json = String::new();
	for _ in 0..depth {
		json.push_str(r#"{"tag":"Box","value":{"modifiers":[],"props":{},"children":["#);
	}
	json.push_str(r#"{"tag":"Nil"}"#);
	for _ in 0..depth {
		json.push_str("]}}");
	}
	json
}

/// A face deeper than the core will carry is refused rather than half-read,
/// so no host draws one it could not read back.
#[test]
fn refuses_a_face_deeper_than_the_core_carries() {
	assert!(parse_renderer_node_json(nested_boxes(MAX_FACE_DEPTH as usize)).is_ok());
	std::assert_matches!(
		parse_renderer_node_json(nested_boxes(MAX_FACE_DEPTH as usize + 1)),
		Err(NativeRendererError::TooDeep { .. })
	);
}

/// `children` wrapped in a `Materials` node with one layer, in the shape the
/// generated client writes: the ID as hex, numbers as their bit patterns.
fn materials_around(material_hex: &str, children: &str) -> String {
	format!(
		r#"{{"tag":"Materials","value":{{"props":{{"layers":[{{"material":"0x{material_hex}","args":[{{"tag":"Float","value":1069547520}},{{"tag":"Vec2","value":[1,2]}},{{"tag":"SamplerFloat","value":{{"tag":"Noise"}}}},{{"tag":"SamplerVec4","value":{{"tag":"Source","value":{{"tag":"Archive","value":"mask.png"}}}}}}]}}]}},"children":[{children}]}}}}"#
	)
}

#[test]
fn reads_a_materials_node_as_the_client_writes_it() {
	let json = materials_around(&"07".repeat(32), r#"{"tag":"Nil"}"#);

	assert_eq!(
		parse_renderer_node_json(json).expect("a materials face reads"),
		latest::RendererNode::Materials {
			props: latest::MaterialsProps {
				layers: vec![latest::MaterialInstance {
					material: [7; 32],
					args: vec![
						latest::Parameter::Float(1.5f32.to_bits()),
						latest::Parameter::Vec2([1, 2]),
						latest::Parameter::SamplerFloat(latest::ImageRef::Noise),
						latest::Parameter::SamplerVec4(latest::ImageRef::Source(
							latest::ImageSource::Archive("mask.png".to_string()),
						)),
					],
				}],
			},
			children: vec![latest::RendererNode::Nil],
		}
	);
}

#[test]
fn refuses_a_material_id_that_is_not_32_bytes() {
	let json = materials_around(&"07".repeat(31), r#"{"tag":"Nil"}"#);

	std::assert_matches!(
		parse_renderer_node_json(json),
		Err(NativeRendererError::Malformed { .. })
	);
}

/// A `Materials` node holds children like any container, so it cannot hide a
/// tree deeper than the core carries.
#[test]
fn counts_depth_through_a_materials_node() {
	let one_too_deep = nested_boxes(MAX_FACE_DEPTH as usize);

	std::assert_matches!(
		parse_renderer_node_json(materials_around(&"07".repeat(32), &one_too_deep)),
		Err(NativeRendererError::TooDeep { .. })
	);
}

/// `boxes` boxes around a `Materials` node with one layer.
fn materials_under_boxes(boxes: usize) -> String {
	let open = r#"{"tag":"Box","value":{"modifiers":[],"props":{},"children":["#.repeat(boxes);
	format!("{open}{}{}", materials_around(&"07".repeat(32), ""), "]}}".repeat(boxes))
}

/// Whatever face the reader accepts reads back after it is kept, layers
/// included, so a host never draws a face it cannot keep.
#[test]
fn the_deepest_face_with_materials_reads_back_once_kept() {
	let layer_levels = 2;
	let deepest =
		parse_renderer_node_json(materials_under_boxes(MAX_FACE_DEPTH as usize - layer_levels))
			.expect("the deepest materials face reads");

	let (_dir, db) = crate::store::open_temporary_core_db();
	let cards = futures::executor::block_on(crate::pocket_cards::PocketCards::open(db, Vec::new()))
		.unwrap();
	let product = ProductId::for_test("loyalty.dot");
	futures::executor::block_on(cards.add(
		product.clone(),
		"stamps".into(),
		"Stamps".into(),
		deepest.clone(),
	))
	.unwrap();
	assert_eq!(
		futures::executor::block_on(cards.face(
			product,
			"stamps".into(),
			truapi::latest::PocketCardSide::Front,
		))
		.unwrap(),
		Some(deepest)
	);
	std::assert_matches!(
		parse_renderer_node_json(materials_under_boxes(MAX_FACE_DEPTH as usize - layer_levels + 1)),
		Err(NativeRendererError::TooDeep { .. })
	);
}

/// A product chooses how deep its preview nests, and a host reads it before
/// the user approved anything, on whatever thread it happens to be on. The
/// deepest face the bracket bound lets through is refused on a thread with
/// less stack than any host gives one, rather than overflowing it and taking
/// the app down.
#[test]
fn a_face_at_the_nesting_bound_is_refused_on_a_small_host_stack() {
	let json = nested_boxes(MAX_FACE_JSON_NESTING as usize / 3);

	let read = std::thread::Builder::new()
		.stack_size(256 * 1024)
		.spawn(move || parse_renderer_node_json(json))
		.expect("host thread starts")
		.join()
		.expect("host thread survives the read");

	std::assert_matches!(read, Err(NativeRendererError::TooDeep { .. }));
}

/// A host that cannot start the reader's thread, short of memory or of
/// threads, gets an error it can show, not a panic, which a release build
/// turns into an abort of the whole app.
#[cfg(target_pointer_width = "64")]
#[test]
fn a_face_reader_that_cannot_start_is_an_error_not_a_crash() {
	let no_thread_has_this_much_stack = 1 << 47;

	std::assert_matches!(
		read_face_on_stack(nested_boxes(1), no_thread_has_this_much_stack),
		Err(NativeRendererError::ReaderUnavailable { .. })
	);
}
