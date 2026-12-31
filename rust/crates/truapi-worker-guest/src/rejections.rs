//! Promise rejections without a handler, reported to the host.

use std::{cell::RefCell, rc::Rc};

use rquickjs::{CaughtError, Ctx, Exception, Persistent, Runtime, Value};

use truapi_worker_abi::{GuestHost, LogLevel};

struct Rejection {
	promise: Persistent<Value<'static>>,
	reason: Persistent<Value<'static>>,
}

type Pending = RefCell<Vec<Rejection>>;

/// The promises rejected without a handler since the last [report](Self::report).
///
/// A script may attach the handler after the rejection, so a rejection counts as
/// unhandled only once the promise jobs of its turn have run.
///
/// The list holds QuickJS values, which QuickJS must release before the runtime ends.
/// [`report`](Self::report) leaves the list empty, so every block that runs the script
/// ends with it.
#[derive(Default)]
pub struct UnhandledRejections {
	pending: Rc<Pending>,
}

impl UnhandledRejections {
	/// Have `runtime` record rejections here.
	pub fn track(&self, runtime: &Runtime) {
		let pending = self.pending.clone();
		runtime.set_host_promise_rejection_tracker(Some(Box::new(
			move |ctx, promise, reason, is_handled| {
				if is_handled {
					forget(&pending, &ctx, &promise);
				} else {
					pending.borrow_mut().push(Rejection {
						promise: Persistent::save(&ctx, promise),
						reason: Persistent::save(&ctx, reason),
					});
				}
			},
		)));
	}

	/// Stop tracking `promise`, whose rejection the caller reports itself.
	pub fn forget<'js>(&self, ctx: &Ctx<'js>, promise: &Value<'js>) {
		forget(&self.pending, ctx, promise);
	}

	/// Log each rejection that still has no handler, and leave the list empty.
	pub fn report(&self, ctx: &Ctx<'_>, host: &impl GuestHost) {
		for rejection in self.pending.take() {
			let Ok(reason) = rejection.reason.restore(ctx) else { continue };
			host.log(LogLevel::Error, &format!("unhandled promise rejection: {}", thrown(reason)));
		}
		// Reading an error's message can run the script's getters, and a promise one of
		// them rejects is recorded while the loop runs.
		self.pending.borrow_mut().clear();
	}
}

/// What a promise was rejected with, in the form that prints an error's message and stack.
pub fn thrown(reason: Value<'_>) -> CaughtError<'_> {
	match reason.as_object().cloned().and_then(Exception::from_object) {
		Some(exception) => CaughtError::Exception(exception),
		None => CaughtError::Value(reason),
	}
}

fn forget<'js>(pending: &Pending, ctx: &Ctx<'js>, promise: &Value<'js>) {
	pending.borrow_mut().retain(|rejection| {
		rejection.promise.clone().restore(ctx).is_ok_and(|kept| kept != *promise)
	});
}
