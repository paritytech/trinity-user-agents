//! Evaluates the SDK and product entry, then services host frames, timers and promise jobs.

use super::{EVENTS_LIMIT, Event, FRAME_LIMIT, Inbox, transport::Outbound};
use crate::WorkerAttempt;
use core::{cell::RefCell, time::Duration};
use rquickjs::{
	CatchResultExt, Context, Ctx, Exception, Function, Module, Object, Persistent, Promise,
	Runtime, TypedArray, context::intrinsic,
};
use std::{
	collections::HashMap,
	rc::Rc,
	sync::{
		Arc,
		mpsc::{Receiver, RecvTimeoutError, TryRecvError},
	},
	time::Instant,
};

const BOOTSTRAP: &str = include_str!("../../../generated/quickjs_bootstrap.js");
const JOBS_PER_TURN: usize = 32;

type EcmaScript = (
	intrinsic::Date,
	intrinsic::Eval,
	intrinsic::RegExpCompiler,
	intrinsic::RegExp,
	intrinsic::Json,
	intrinsic::Proxy,
	intrinsic::MapSet,
	intrinsic::TypedArrays,
	intrinsic::Promise,
	intrinsic::WeakRef,
);

struct Client {
	receive: Persistent<Function<'static>>,
	timer: Persistent<Function<'static>>,
	close: Persistent<Function<'static>>,
}

type Timers = Rc<RefCell<HashMap<u32, Instant>>>;

/// A failed interpreter setup or JavaScript evaluation.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum Error {
	/// The interpreter could not allocate its runtime or context.
	#[error(transparent)]
	Runtime(#[from] rquickjs::Error),
	/// A JavaScript exception captured before its context closes.
	#[error("{0}")]
	Exception(String),
}

impl From<rquickjs::CaughtError<'_>> for Error {
	fn from(error: rquickjs::CaughtError) -> Self {
		Self::Exception(error.to_string())
	}
}

/// Runs one interpreter until retirement or a JavaScript error.
///
/// The SDK must agree on the wire codec before any product code can run.
pub fn run(
	inbox: &Arc<Inbox>,
	events: Receiver<Event>,
	outbound: Outbound,
	entry: String,
	source: String,
	attempt: &WorkerAttempt,
) -> Result<(), Error> {
	let runtime = Runtime::new()?;
	runtime.set_memory_limit(64 * 1024 * 1024);
	runtime.set_max_stack_size(512 * 1024);
	let stop = inbox.clone();
	runtime.set_interrupt_handler(Some(Box::new(move || stop.stopped.get().is_some())));
	let context = Context::custom::<EcmaScript>(&runtime)?;
	let timers = Rc::new(RefCell::new(HashMap::new()));
	let (client, handshake) = context.with(|ctx| {
		ctx.globals().remove("queueMicrotask")?;
		connect(&ctx, outbound, &timers, inbox.clone()).catch(&ctx).map_err(Error::from)
	})?;
	let mut loading = Some(handshake);
	let mut module = Some((entry, source));
	while inbox.stopped.get().is_none() {
		for _ in 0..JOBS_PER_TURN {
			if !runtime.execute_pending_job().map_err(|error| {
				error.0.with(|ctx| {
					Error::from(rquickjs::CaughtError::from_error(&ctx, rquickjs::Error::Exception))
				})
			})? {
				break;
			}
		}
		if let Some(promise) = &loading {
			let resolved = context.with(|ctx| {
				let promise = promise.clone().restore(&ctx)?;
				promise.result::<()>().transpose().catch(&ctx).map_err(Error::from)
			})?;
			if resolved.is_some() {
				if let Some((entry, source)) = module.take() {
					loading = Some(context.with(|ctx| {
						let promise = Module::evaluate(ctx.clone(), entry, source)
							.catch(&ctx)
							.map_err(Error::from)?;
						Ok::<_, Error>(Persistent::save(&ctx, promise))
					})?);
					continue;
				}
				loading = None;
				if !attempt.module_started() {
					break;
				}
			}
		}
		let timer = timers.borrow().iter().min_by_key(|(_, at)| *at).map(|(&id, &at)| (id, at));
		let now = Instant::now();
		if let Some((id, at)) = timer &&
			at <= now
		{
			timers.borrow_mut().remove(&id);
			context.with(|ctx| {
				client
					.timer
					.clone()
					.restore(&ctx)
					.and_then(|timer| timer.call::<_, ()>((id,)))
					.catch(&ctx)
					.map_err(Error::from)
			})?;
		}
		let event = if runtime.is_job_pending() || timer.is_some_and(|(_, at)| at <= now) {
			match events.try_recv() {
				Ok(event) => Some(event),
				Err(TryRecvError::Empty) => None,
				Err(TryRecvError::Disconnected) => break,
			}
		} else if let Some((_, at)) = timer {
			match events.recv_timeout(at.saturating_duration_since(now)) {
				Ok(event) => Some(event),
				Err(RecvTimeoutError::Timeout) => None,
				Err(RecvTimeoutError::Disconnected) => break,
			}
		} else {
			events.recv().ok()
		};
		if let Some(event) = event {
			context.with(|ctx| deliver(&ctx, &client, event).catch(&ctx).map_err(Error::from))?;
		}
	}
	Ok(())
}

fn deliver<'js>(ctx: &Ctx<'js>, client: &Client, event: Event) -> rquickjs::Result<()> {
	match event {
		Event::Frame(bytes, _permit) => client
			.receive
			.clone()
			.restore(ctx)?
			.call((TypedArray::new_copy(ctx.clone(), bytes)?,)),
		Event::Failed(error) => {
			let reason = format!("QuickJS frame dispatch failed: {error}");
			client.close.clone().restore(ctx)?.call::<_, ()>((reason.as_str(),))?;
			Err(Exception::throw_message(ctx, &reason))
		},
		Event::Wake => Ok(()),
	}
}

fn connect<'js>(
	ctx: &Ctx<'js>,
	outbound: Outbound,
	timers: &Timers,
	inbox: Arc<Inbox>,
) -> rquickjs::Result<(Client, Persistent<Promise<'static>>)> {
	let channel = Object::new(ctx.clone())?;
	channel.set(
		"send",
		Function::new(ctx.clone(), move |ctx: Ctx<'js>, bytes: TypedArray<'js, u8>| {
			let size = bytes
				.as_raw()
				.ok_or_else(|| Exception::throw_type(&ctx, "detached QuickJS frame"))?
				.len();
			if size > FRAME_LIMIT {
				return Err(Exception::throw_message(&ctx, "QuickJS outbound frame exceeds 8 MiB"));
			}
			let mut frame = Vec::with_capacity(size);
			for index in 0..size {
				if index % 1024 == 0 && inbox.stopped.get().is_some() {
					return Err(Exception::throw_message(&ctx, "QuickJS worker stopped"));
				}
				let index = u32::try_from(index).expect("frame size limited to 8 MiB");
				frame.push(bytes.as_object().get::<_, u8>(index)?);
			}
			outbound
				.send(frame)
				.map_err(|reason| Exception::throw_message(&ctx, &reason.to_string()))
		})?,
	)?;
	let schedule = timers.clone();
	channel.set(
		"setTimer",
		Function::new(ctx.clone(), move |ctx: Ctx<'js>, id: u32, delay: u32| {
			let mut schedule = schedule.borrow_mut();
			if schedule.len() >= EVENTS_LIMIT && !schedule.contains_key(&id) {
				return Err(Exception::throw_message(&ctx, "QuickJS timer limit exceeded"));
			}
			schedule.insert(id, Instant::now() + Duration::from_millis(u64::from(delay)));
			Ok(())
		})?,
	)?;
	let schedule = timers.clone();
	channel.set(
		"clearTimer",
		Function::new(ctx.clone(), move |id: u32| {
			schedule.borrow_mut().remove(&id);
		})?,
	)?;
	let registration = Rc::new(RefCell::new(None));
	let client = registration.clone();
	let connect = Function::new(
		ctx.clone(),
		move |ctx: Ctx<'js>, receive: Function<'js>, timer: Function<'js>, close: Function<'js>| {
			if client.borrow().is_some() {
				return Err(Exception::throw_message(&ctx, "QuickJS transport already registered"));
			}
			client.replace(Some(Client {
				receive: Persistent::save(&ctx, receive),
				timer: Persistent::save(&ctx, timer),
				close: Persistent::save(&ctx, close),
			}));
			Ok(channel.clone())
		},
	)?;
	ctx.globals().set("__truapiConnect", connect)?;
	let handshake = ctx.eval::<Promise, _>(BOOTSTRAP)?;
	ctx.globals().remove("__truapiConnect")?;
	let client = registration
		.take()
		.ok_or_else(|| Exception::throw_message(ctx, "QuickJS SDK did not connect"))?;
	Ok((client, Persistent::save(ctx, handshake)))
}
