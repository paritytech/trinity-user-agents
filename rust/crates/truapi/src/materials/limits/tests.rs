use parity_scale_codec::Compact;
use truapi::latest::{
	BoxProps, ColumnProps, DragAxis, ImageRef, ImageSource, MaterialFailure, MaterialInstance,
	MaterialsProps, Parameter, Region, RendererNode, ReplayProps, TouchCondition, TouchProps,
	TouchTrigger, TrailProps,
};

use super::*;
use crate::materials::touch_nodes;

const OVER: Option<MaterialFailure> = Some(MaterialFailure::LimitExceeded);

fn image(index: usize) -> ImageRef {
	ImageRef::Source(ImageSource::Archive(format!("{index}.png")))
}

fn layer(material: u8, images: impl IntoIterator<Item = ImageRef>) -> MaterialInstance {
	MaterialInstance {
		material: [material; 32],
		args: images.into_iter().map(Parameter::SamplerFloat).collect(),
	}
}

fn layers(count: usize, material: u8) -> Vec<MaterialInstance> {
	(0..count).map(|_| layer(material, [])).collect()
}

fn node(layers: Vec<MaterialInstance>, children: Vec<RendererNode>) -> RendererNode {
	RendererNode::Materials { props: MaterialsProps { layers, bleed: Compact(0) }, children }
}

fn tree(nodes: Vec<RendererNode>) -> RendererNode {
	RendererNode::Box {
		modifiers: Vec::new(),
		props: BoxProps { content_alignment: None },
		children: nodes,
	}
}

#[test]
fn a_node_draws_with_16_layers_and_falls_back_with_17() {
	let failures = tree_failures(&tree(vec![node(layers(16, 0), vec![])]));
	assert_eq!(failures, [None]);

	let failures = tree_failures(&tree(vec![node(layers(17, 0), vec![])]));
	assert_eq!(failures, [OVER]);
}

/// Each image argument takes a texture slot, the noise image's too.
#[test]
fn a_layer_draws_with_13_image_arguments_and_falls_back_with_14() {
	let thirteen: Vec<_> = (0..12).map(image).chain([ImageRef::Noise]).collect();
	let failures = tree_failures(&tree(vec![node(vec![layer(0, thirteen.clone())], vec![])]));
	assert_eq!(failures, [None]);

	let fourteen = thirteen.into_iter().chain([ImageRef::Noise]);
	let failures = tree_failures(&tree(vec![node(vec![layer(0, fourteen)], vec![])]));
	assert_eq!(failures, [OVER]);
}

/// The node that would make the 33rd layer falls back. It adds nothing, so a
/// later node that brings the tree to exactly 32 still draws, and every host
/// falls back at the same nodes.
#[test]
fn the_node_that_would_pass_32_layers_falls_back_and_a_later_one_that_fits_draws() {
	let nodes = [16, 10, 7, 6].map(|count| node(layers(count, 0), vec![]));

	assert_eq!(tree_failures(&tree(nodes.to_vec())), [None, None, OVER, None]);
}

#[test]
fn the_17th_distinct_material_falls_back_and_a_repeated_one_does_not_count() {
	let mut nodes: Vec<_> =
		(0..17).map(|material| node(vec![layer(material, [])], vec![])).collect();
	nodes.push(node(vec![layer(0, [])], vec![]));

	let mut expected = vec![None; 16];
	expected.extend([OVER, None]);
	assert_eq!(tree_failures(&tree(nodes)), expected);
}

#[test]
fn the_17th_distinct_image_falls_back_and_repeats_and_noise_do_not_count() {
	let nodes = vec![
		node(vec![layer(0, (0..13).map(image)), layer(0, (13..16).map(image))], vec![]),
		node(vec![layer(0, [image(16)])], vec![]),
		node(vec![layer(0, [image(0), ImageRef::Noise])], vec![]),
	];

	assert_eq!(tree_failures(&tree(nodes)), [None, OVER, None]);
}

/// Nodes are numbered depth first, as failure reports number them. A nested
/// node falls back without taking its ancestor with it, and its layers do not
/// count: here they would make the last node the 33rd layer.
#[test]
fn a_nested_node_falls_back_alone_and_comes_before_the_next_sibling() {
	let nested = node(layers(1, 0), vec![]);
	let nodes = vec![node(layers(16, 0), vec![nested]), node(layers(16, 0), vec![])];

	assert_eq!(tree_failures(&tree(nodes)), [None, OVER, None]);
}

/// Shaderlab refuses a stack without layers, so hosts report it too.
#[test]
fn a_node_without_layers_is_an_invalid_stack() {
	assert_eq!(
		tree_failures(&tree(vec![node(Vec::new(), vec![])])),
		[Some(MaterialFailure::InvalidStack)]
	);
}

/// A node that breaks the image total adds none of its materials either, or
/// adding totals one at a time would pass the edge tests above.
#[test]
fn a_node_over_one_total_adds_nothing_to_the_others() {
	let mut nodes = vec![
		node(vec![layer(0, (0..13).map(image)), layer(0, (13..16).map(image))], vec![]),
		node(vec![layer(99, [image(16)])], vec![]),
	];
	nodes.extend((1..16).map(|material| node(vec![layer(material, [])], vec![])));

	let mut expected = vec![None, OVER];
	expected.extend([None; 15]);
	assert_eq!(tree_failures(&tree(nodes)), expected);
}

const INVALID: Option<MaterialFailure> = Some(MaterialFailure::InvalidStack);

fn touch_layer(args: Vec<Parameter>) -> RendererNode {
	node(vec![MaterialInstance { material: [0; 32], args }], vec![])
}

fn touch(trail: bool, triggers: Vec<TouchCondition>, children: Vec<RendererNode>) -> RendererNode {
	RendererNode::Touch {
		props: TouchProps {
			drag: DragAxis::Any,
			trail: trail.then_some(TrailProps { radius: Compact(20) }),
			triggers: triggers
				.into_iter()
				.map(|when| TouchTrigger { when, action: "revealed".to_string() })
				.collect(),
			replay: None,
		},
		children,
	}
}

/// A touch argument outside a `Touch` node has no finger to read, so every
/// host draws its node plain. The clock needs no `Touch` node.
#[test]
fn a_touch_argument_needs_a_touch_node_around_it() {
	let finger = || touch_layer(vec![Parameter::Touch, Parameter::TouchState]);
	let clock = touch_layer(vec![Parameter::Elapsed]);

	assert_eq!(tree_failures(&tree(vec![finger(), clock])), [INVALID, None]);
	assert_eq!(tree_failures(&touch(false, Vec::new(), vec![finger()])), [None]);
}

/// Only a node over a limit adds nothing to the totals. One refused for a
/// touch argument nothing feeds still counts, and a limit it breaks is the
/// reason it reports, so every host falls back at the same nodes.
#[test]
fn a_node_with_an_unfed_touch_argument_counts_toward_the_totals() {
	let mut unfed_layers = layers(16, 0);
	unfed_layers[0].args = vec![Parameter::Touch];
	let unfed = node(unfed_layers, vec![]);
	let full = node(layers(16, 0), vec![]);

	assert_eq!(
		[
			tree_failures(&tree(vec![unfed.clone(), full.clone(), full.clone()])),
			tree_failures(&tree(vec![full.clone(), full, unfed])),
		],
		[vec![INVALID, None, OVER], vec![None, None, OVER]]
	);
}

/// A bleed of 64 covers the design's flash, 60 points past the card. More
/// would let one card draw over a screen of its neighbours.
#[test]
fn a_node_draws_with_a_bleed_of_64_and_falls_back_with_65() {
	let bleeding = |bleed| RendererNode::Materials {
		props: MaterialsProps { layers: layers(1, 0), bleed: Compact(bleed) },
		children: Vec::new(),
	};

	assert_eq!(tree_failures(&tree(vec![bleeding(64), bleeding(65)])), [None, OVER]);
}

#[test]
fn the_replay_clock_needs_a_touch_node_that_keeps_one() {
	let story = || touch_layer(vec![Parameter::Replay]);
	let replaying = |children| match touch(false, Vec::new(), children) {
		RendererNode::Touch { props, children } => RendererNode::Touch {
			props: TouchProps { replay: Some(ReplayProps { length: 2200 }), ..props },
			children,
		},
		_ => unreachable!(),
	};

	assert_eq!(tree_failures(&story()), [INVALID]);
	assert_eq!(tree_failures(&touch(false, Vec::new(), vec![story()])), [INVALID]);
	assert_eq!(tree_failures(&replaying(vec![story()])), [None]);
}

#[test]
fn the_trail_needs_a_touch_node_that_keeps_one() {
	let trail = || touch_layer(vec![Parameter::SamplerFloat(ImageRef::Trail)]);

	assert_eq!(tree_failures(&touch(false, Vec::new(), vec![trail()])), [INVALID]);
	assert_eq!(tree_failures(&touch(true, Vec::new(), vec![trail()])), [None]);
}

/// The fifth `Touch` node and one breaking its own limits draw like a `Box`,
/// so the materials inside, with no other `Touch` node around them, read no
/// finger.
#[test]
fn a_touch_node_past_a_limit_takes_no_touch() {
	let finger = || touch_layer(vec![Parameter::Touch]);
	let five: Vec<_> = (0..5).map(|_| touch(false, Vec::new(), vec![finger()])).collect();
	let five = tree(five);
	assert_eq!(touch_nodes(&five), [true, true, true, true, false]);
	assert_eq!(tree_failures(&five), [None, None, None, None, INVALID]);

	let region = Region { x: 900, y: 0, width: 101, height: 1000 };
	let invalid = [
		touch(false, vec![TouchCondition::TrailCovers(600)], vec![finger()]),
		touch(false, vec![TouchCondition::Tap(region)], vec![finger()]),
		touch(true, vec![TouchCondition::TrailCovers(600); 9], vec![finger()]),
	];
	for node in invalid {
		assert_eq!((touch_nodes(&node), tree_failures(&node)), (vec![false], vec![INVALID]));
	}
	let eight = touch(true, vec![TouchCondition::TrailCovers(600); 8], vec![finger()]);
	assert_eq!(touch_nodes(&eight), [true]);
}

/// A nested `Touch` node takes no touch and draws its children like a `Box`,
/// so the materials inside read the finger and the trail of the `Touch` node
/// around it, as they would through any other layout.
#[test]
fn materials_under_a_nested_touch_node_read_the_touch_node_around_it() {
	let finger = touch_layer(vec![Parameter::Touch, Parameter::SamplerFloat(ImageRef::Trail)]);
	let column = RendererNode::Column {
		modifiers: Vec::new(),
		props: ColumnProps { horizontal_alignment: None, vertical_arrangement: None },
		children: vec![touch(false, Vec::new(), vec![finger])],
	};
	let outer = touch(true, Vec::new(), vec![column]);

	assert_eq!((touch_nodes(&outer), tree_failures(&outer)), (vec![true, false], vec![None]));
}

/// A refused `Touch` node adds nothing to the per-tree totals, so four valid
/// nodes after it all take touch.
#[test]
fn a_refused_touch_node_leaves_the_four_slots_to_valid_ones() {
	let finger = || touch_layer(vec![Parameter::Touch]);
	let refused = touch(false, vec![TouchCondition::TrailCovers(600)], vec![finger()]);
	let valid = (0..4).map(|_| touch(false, Vec::new(), vec![finger()]));
	let refused_first = tree(std::iter::once(refused).chain(valid).collect());

	assert_eq!(touch_nodes(&refused_first), [false, true, true, true, true]);
}
