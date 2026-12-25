//! [`Running`]: what G1 and G3 hold in memory and share with the plug-ins.

use std::{collections::HashMap, sync::Arc};

use parking_lot::RwLock;

use crate::coinage::{ChainParams, assembly::Funding, operation::OpKey};

/// The state G1 and G3 hold in memory and share with the plug-ins: closed
/// until G3's start sequence has run, then the parameters of the last
/// runtime check that passed, whether the latest check failed, and the
/// funding capability of each top-up that has not ended.
#[derive(Clone, Default)]
pub struct Running(Arc<RwLock<Option<RunningState>>>);

/// What [`Running`] holds once open.
#[derive(Clone)]
pub struct RunningState {
	/// The parameters of the last runtime check that passed.
	pub params: ChainParams,
	/// Whether the latest runtime check failed.
	pub check_failed: bool,
	/// The funding capability of each top-up that has not ended.
	pub funding: HashMap<OpKey, Arc<dyn Funding>>,
}

impl Running {
	/// A closed handle.
	pub fn new() -> Self {
		Self::default()
	}

	/// Opens the handle with `state`; G3 calls it at the end of its start
	/// sequence.
	pub fn open(&self, state: RunningState) {
		*self.0.write() = Some(state);
	}

	/// Changes the open state; nothing happens while the handle is closed.
	pub fn update(&self, change: impl FnOnce(&mut RunningState)) {
		if let Some(state) = self.0.write().as_mut() {
			change(state);
		}
	}

	/// The open state, or none while closed.
	pub fn state(&self) -> Option<RunningState> {
		self.0.read().clone()
	}
}
