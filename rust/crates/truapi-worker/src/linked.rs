//! QuickJS linked into this process, with nothing between it and the process's memory.

use std::rc::Rc;

use truapi_worker_abi::{GuestHost, GuestLimits, HttpFailure, HttpResponse, TimeSettings};
use truapi_worker_guest::Guest;

use crate::{
	Trap, WorkerStop,
	engine_usage::EngineUsage,
	session::{FailedStart, GuestEngine},
};

/// QuickJS linked into this process never traps: a fault in it is a fault of the process.
impl<G: GuestHost + 'static> GuestEngine<G> for Guest<G> {
	/// QuickJS recurses on the native stack, so it is larger than the JavaScript stack
	/// limit.
	const THREAD_STACK_BYTES: usize = 4 << 20;

	fn start(
		host: Rc<G>,
		limits: &GuestLimits,
		time: &TimeSettings,
		entry: &str,
	) -> Result<Self, FailedStart> {
		Guest::start(host, limits, time, entry)
			.map_err(|error| FailedStart { reason: WorkerStop::StartFailed(error), usage: None })
	}

	fn deliver_frame(&self, frame: Vec<u8>) -> Result<(), Trap> {
		Guest::deliver_frame(self, frame);
		Ok(())
	}

	fn fire_timer(&self, id: u32) -> Result<(), Trap> {
		Guest::fire_timer(self, id);
		Ok(())
	}

	fn complete_request(
		&self,
		id: u32,
		outcome: Result<HttpResponse, HttpFailure>,
	) -> Result<(), Trap> {
		Guest::complete_request(self, id, outcome);
		Ok(())
	}

	/// The process bounds this engine, and it measures nothing of its own.
	fn usage(&self) -> Option<EngineUsage> {
		None
	}
}
