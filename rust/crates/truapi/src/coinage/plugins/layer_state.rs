//! [`SharedLayerState`]: what the running layer shares with the plug-ins.

use std::{collections::HashMap, sync::Arc};

use parking_lot::RwLock;

use crate::coinage::{ChainParams, assembly::TopUpSigner, operation::OpKey};

/// The state of the running layer, which the layer writes and the plug-ins read.
///
/// The durability layer has the plug-ins before the coinage layer starts, so it can call
/// them early. They find no state then, and build nothing.
#[derive(Clone, Default)]
pub struct SharedLayerState(Arc<RwLock<Option<LayerState>>>);

/// What the plug-ins need from the running layer.
#[derive(Clone)]
pub struct LayerState {
	/// The parameters of the last runtime check that passed.
	pub params: ChainParams,
	/// Whether the latest runtime check failed. Nothing is built then.
	pub check_failed: bool,
	/// What signs for the payer of each top-up that has not ended.
	pub top_up_signers: HashMap<OpKey, Arc<dyn TopUpSigner>>,
}

impl SharedLayerState {
	/// The shared state of a layer that has not started.
	pub fn new() -> Self {
		Self::default()
	}

	/// Shares `state`, once the layer has started. From now on transactions are built.
	pub fn open(&self, state: LayerState) {
		*self.0.write() = Some(state);
	}

	/// Changes the state. Does nothing before the layer has started.
	pub fn update(&self, change: impl FnOnce(&mut LayerState)) {
		if let Some(state) = self.0.write().as_mut() {
			change(state);
		}
	}

	/// The state, or none before the layer has started.
	pub fn current(&self) -> Option<LayerState> {
		self.0.read().clone()
	}
}
