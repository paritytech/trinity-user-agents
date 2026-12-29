//! One worker's QuickJS runtime.

use core::fmt;
use std::rc::Rc;

use rquickjs::{
	CatchResultExt, CaughtError, Context, Ctx, Function, Module, Promise, Runtime, TypedArray,
	Value, function::This, promise::PromiseState,
};

use crate::{
	GuestHost, LogLevel,
	environment::{self, Entrypoints},
	modules::{self, HostLoader, ModuleResolver},
	rejections::{self, UnhandledRejections},
};

/// What QuickJS enforces on the script from inside.
pub struct GuestLimits {
	/// Largest size of the QuickJS heap. Past it an allocation throws an out-of-memory
	/// error the script can catch.
	pub heap_bytes: usize,
	/// Deepest the JavaScript stack may grow before QuickJS throws a `RangeError`.
	pub stack_bytes: usize,
}

/// Why a guest did not start.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum StartError {
	/// The entry is not a path inside the worker's folder.
	InvalidEntry,
	/// QuickJS or the worker environment could not be set up. Carries QuickJS's error.
	Engine(String),
	/// The entry module could not be loaded, or threw while evaluating. Carries the
	/// script's error.
	Entry(String),
}

impl fmt::Display for StartError {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::InvalidEntry => {
				formatter.write_str("the entry is not a path in the worker's folder")
			},
			Self::Engine(error) => write!(formatter, "QuickJS could not be set up: {error}"),
			Self::Entry(error) => write!(formatter, "the entry module failed: {error}"),
		}
	}
}

/// A started worker's JavaScript state and the host it calls.
pub struct Guest<H> {
	// Fields drop in declaration order: QuickJS values before the context, and the
	// context before its runtime.
	entrypoints: Entrypoints,
	context: Context,
	_runtime: Runtime,
	host: Rc<H>,
	rejections: UnhandledRejections,
}

impl<H: GuestHost + 'static> Guest<H> {
	/// Set up the worker environment and evaluate `entry`, a module path relative to the
	/// worker's folder.
	///
	/// Returns once the entry and the promise jobs it queued have run, and logs each
	/// promise they left rejected without a handler, as every later turn does. An entry still
	/// awaiting at its top level has started, and the host hears through
	/// [`GuestHost::entry_failed`] if it then throws. The guest shares `host` with the
	/// callbacks QuickJS keeps for as long as the guest lives.
	pub fn start(host: Rc<H>, limits: &GuestLimits, entry: &str) -> Result<Self, StartError> {
		let entry =
			modules::resolve_name("", &format!("/{entry}")).ok_or(StartError::InvalidEntry)?;
		let engine_error = |error: rquickjs::Error| StartError::Engine(error.to_string());
		let runtime = Runtime::new().map_err(engine_error)?;
		runtime.set_memory_limit(limits.heap_bytes);
		runtime.set_max_stack_size(limits.stack_bytes);
		runtime.set_loader(ModuleResolver, HostLoader::new(host.clone()));
		let interrupting_host = host.clone();
		runtime.set_interrupt_handler(Some(Box::new(move || interrupting_host.should_interrupt())));
		let rejections = UnhandledRejections::default();
		rejections.track(&runtime);
		let context = Context::full(&runtime).map_err(engine_error)?;

		let entrypoints = context.with(|ctx| {
			let started = evaluate_entry(&ctx, &host, &rejections, &entry);
			rejections.report(&ctx, &*host);
			started
		})?;
		Ok(Self { entrypoints, context, _runtime: runtime, host, rejections })
	}

	/// Hand one frame from the core to the script, then run the promise jobs it queued.
	///
	/// A frame is dropped, and a warning logged, while the script has no subscriber on the
	/// transport.
	pub fn deliver_frame(&self, frame: Vec<u8>) {
		self.call(|ctx| {
			// The copy lives in QuickJS's heap, so the memory limit counts frames a script keeps.
			let bytes: TypedArray<u8> = TypedArray::new_copy(ctx.clone(), frame)?;
			if !self.entrypoints.deliver(ctx, bytes)? {
				self.host.log(
					LogLevel::Warn,
					"a frame was dropped: the script has no subscriber on the transport",
				);
			}
			Ok(())
		});
	}

	/// Run the callback of timer `id`, then the promise jobs it queued.
	pub fn fire_timer(&self, id: u32) {
		self.call(|ctx| self.entrypoints.fire_timer(ctx, id));
	}

	fn call(&self, work: impl FnOnce(&Ctx<'_>) -> rquickjs::Result<()>) {
		self.context.with(|ctx| {
			if let Err(error) = work(&ctx).catch(&ctx) {
				self.host.log(LogLevel::Error, &error.to_string());
			}
			run_jobs(&ctx, &*self.host);
			self.rejections.report(&ctx, &*self.host);
		});
	}
}

fn evaluate_entry<H: GuestHost + 'static>(
	ctx: &Ctx<'_>,
	host: &Rc<H>,
	rejections: &UnhandledRejections,
	entry: &str,
) -> Result<Entrypoints, StartError> {
	let entrypoints = environment::install(ctx, host)
		.catch(ctx)
		.map_err(|error| StartError::Engine(error.to_string()))?;
	let imported = Module::import(ctx, format!("/{entry}"))
		.catch(ctx)
		.map_err(|error| StartError::Entry(error.to_string()))?;
	run_jobs(ctx, &**host);
	rejections.forget(ctx, imported.as_value());
	entry_outcome(ctx, &imported)?;
	report_later_failure(ctx, host, &imported)
		.catch(ctx)
		.map_err(|error| StartError::Engine(error.to_string()))?;
	Ok(entrypoints)
}

/// Have `imported` tell `host` if it rejects in a later turn.
fn report_later_failure<'js, H: GuestHost + 'static>(
	ctx: &Ctx<'js>,
	host: &Rc<H>,
	imported: &Promise<'js>,
) -> rquickjs::Result<()> {
	let host = host.clone();
	let report = Function::new(ctx.clone(), move |reason: Value<'_>| {
		host.entry_failed(&rejections::thrown(reason).to_string());
	})?;
	imported.catch()?.call((This(imported.clone()), report))
}

/// Run queued promise jobs until none is left or the host says to stop.
///
/// An interrupt ends only the job that is running. Without the check between jobs, a job
/// that queued its successor would keep the turn running. QuickJS clears the exception of
/// a job that throws, and the script's own handlers see it as a rejection.
fn run_jobs(ctx: &Ctx<'_>, host: &impl GuestHost) {
	while !host.should_interrupt() && ctx.execute_pending_job() {}
}

fn entry_outcome<'js>(ctx: &Ctx<'js>, imported: &Promise<'js>) -> Result<(), StartError> {
	match imported.state() {
		PromiseState::Resolved | PromiseState::Pending => Ok(()),
		PromiseState::Rejected => {
			let thrown = imported.result::<()>().and_then(Result::err);
			Err(StartError::Entry(thrown.map_or_else(
				|| "the entry module threw".to_string(),
				|error| CaughtError::from_error(ctx, error).to_string(),
			)))
		},
	}
}
