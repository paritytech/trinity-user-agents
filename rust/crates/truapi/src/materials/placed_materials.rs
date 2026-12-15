//! Where each `Materials` and `Touch` node sits in its tree.

use truapi::latest::{MaterialsProps, RendererNode, TouchProps};

use super::touch;

/// A `Materials` node as its tree places it.
pub struct PlacedMaterials<'tree> {
	/// The layers, images and bleed the node draws, which the limits check.
	pub props: &'tree MaterialsProps,
	/// Whether another `Materials` node encloses it.
	pub nested: bool,
	/// The props of the nearest `Touch` node around it, when that node takes touch.
	pub touch: Option<&'tree TouchProps>,
}

/// Every `Materials` node in `tree`, depth first.
pub fn materials_nodes(tree: &RendererNode) -> Vec<PlacedMaterials<'_>> {
	let mut visit = Visit::default();
	visit.node(tree, Enclosing::default());
	visit.materials
}

/// Whether each `Touch` node in `tree`, depth first, takes touch. One that
/// does not draws its children like a `Box`.
pub fn touch_nodes(tree: &RendererNode) -> Vec<bool> {
	let mut visit = Visit::default();
	visit.node(tree, Enclosing::default());
	visit.touch_nodes
}

/// What surrounds a node.
#[derive(Clone, Copy, Default)]
struct Enclosing<'tree> {
	in_materials: bool,
	in_touch: bool,
	touch: Option<&'tree TouchProps>,
}

#[derive(Default)]
struct Visit<'tree> {
	materials: Vec<PlacedMaterials<'tree>>,
	touch_nodes: Vec<bool>,
	taking_touch: usize,
}

impl<'tree> Visit<'tree> {
	fn node(&mut self, node: &'tree RendererNode, enclosing: Enclosing<'tree>) {
		let mut inner = enclosing;
		let children = match node {
			RendererNode::Materials { props, children } => {
				self.materials.push(PlacedMaterials {
					props,
					nested: enclosing.in_materials,
					touch: enclosing.touch,
				});
				inner.in_materials = true;
				children
			},
			RendererNode::Touch { props, children } => {
				let takes_touch = !enclosing.in_touch &&
					self.taking_touch < touch::MAX_TREE_TOUCH_NODES &&
					touch::props_valid(props);
				self.touch_nodes.push(takes_touch);
				self.taking_touch += usize::from(takes_touch);
				inner.in_touch = true;
				inner.touch = takes_touch.then_some(props);
				children
			},
			RendererNode::Gesture { children, .. } |
			RendererNode::Box { children, .. } |
			RendererNode::Column { children, .. } |
			RendererNode::Row { children, .. } |
			RendererNode::Text { children, .. } |
			RendererNode::Button { children, .. } => children,
			RendererNode::Nil |
			RendererNode::String { .. } |
			RendererNode::Spacer { .. } |
			RendererNode::TextField { .. } |
			RendererNode::Image { .. } |
			RendererNode::SetOffset { .. } |
			RendererNode::ExtendMask { .. } => return,
		};
		for child in children {
			self.node(child, inner);
		}
	}
}
