//! The raw host bindings, and the script that turns them into the worker's globals.

use std::rc::Rc;

use rquickjs::{Ctx, Exception, Function, Null, Object, Persistent, TypedArray};

use truapi_worker_abi::{GuestHost, HttpFailure, HttpRequest, LogLevel, TimeSettings};

use crate::url_bindings;

const ENVIRONMENT: &str = include_str!("environment.js");
const EVENTS: &str = include_str!("events.js");
const URL: &str = include_str!("url.js");
const FETCH: &str = include_str!("fetch.js");
const INTL: &str = include_str!("intl.js");

/// Most random bytes one call may ask for, the quota `crypto.getRandomValues` has on the
/// web. The bytes are produced outside the script's heap limit.
const MAX_RANDOM_BYTES: usize = 65536;

/// The functions the guest runs the script's handlers through. The script cannot reach
/// them.
///
/// They are QuickJS values, which QuickJS must release before the runtime ends.
pub struct Entrypoints {
	deliver: Persistent<Function<'static>>,
	fire_timer: Persistent<Function<'static>>,
	complete_request: Persistent<Function<'static>>,
}

impl Entrypoints {
	/// Hand `frame` to the script's subscriber. `false` when the script has none.
	pub fn deliver<'js>(
		&self,
		ctx: &Ctx<'js>,
		frame: TypedArray<'js, u8>,
	) -> rquickjs::Result<bool> {
		self.deliver.clone().restore(ctx)?.call((frame,))
	}

	/// Run the callback of timer `id`, if the script has not cleared it.
	pub fn fire_timer(&self, ctx: &Ctx<'_>, id: u32) -> rquickjs::Result<()> {
		self.fire_timer.clone().restore(ctx)?.call((id,))
	}

	/// Settle the script's `fetch` of request `id` with `outcome`: a response as
	/// `fetch.js` takes it, or why there is none.
	pub fn complete_request<'js>(
		&self,
		ctx: &Ctx<'js>,
		id: u32,
		outcome: Result<Object<'js>, HttpFailure>,
	) -> rquickjs::Result<()> {
		let complete = self.complete_request.clone().restore(ctx)?;
		match outcome {
			Ok(answer) => complete.call((id, answer)),
			Err(HttpFailure(reason)) => complete.call((id, Null, reason)),
		}
	}
}

/// Give the script its globals. The script cannot access the bindings afterwards.
pub fn install<H: GuestHost + 'static>(
	ctx: &Ctx<'_>,
	host: &Rc<H>,
	time: &TimeSettings,
) -> rquickjs::Result<Entrypoints> {
	let bindings = Object::new(ctx.clone())?;
	bindings.set("timeZone", time.time_zone.as_str())?;
	bindings.set("hour12", time.hour12)?;

	let frame_host = host.clone();
	bindings.set(
		"frameOut",
		Function::new(ctx.clone(), move |frame: TypedArray<'_, u8>| {
			frame_host.send_frame(&copied_bytes(&frame));
		})?,
	)?;

	let clock_host = host.clone();
	bindings.set("now", Function::new(ctx.clone(), move || clock_host.now_ms())?)?;

	let random_host = host.clone();
	bindings.set(
		"randomBytes",
		Function::new(ctx.clone(), move |ctx: Ctx<'_>, len: usize| {
			if len > MAX_RANDOM_BYTES {
				let refusal = format!("getRandomValues fills at most {MAX_RANDOM_BYTES} bytes");
				return Err(Exception::throw_range(&ctx, &refusal));
			}
			let mut bytes = vec![0; len];
			random_host.fill_random(&mut bytes);
			Ok(bytes)
		})?,
	)?;

	let set_host = host.clone();
	bindings.set(
		"timerSet",
		Function::new(ctx.clone(), move |id: u32, delay_ms: f64| set_host.set_timer(id, delay_ms))?,
	)?;

	let clear_host = host.clone();
	bindings.set(
		"timerClear",
		Function::new(ctx.clone(), move |id: u32| clear_host.clear_timer(id))?,
	)?;

	let levels = [
		("logDebug", LogLevel::Debug),
		("logInfo", LogLevel::Info),
		("logWarn", LogLevel::Warn),
		("logError", LogLevel::Error),
	];
	for (name, level) in levels {
		let log_host = host.clone();
		bindings.set(
			name,
			Function::new(ctx.clone(), move |message: String| log_host.log(level, &message))?,
		)?;
	}

	bindings.set("utf8Encode", Function::new(ctx.clone(), utf8_encode)?)?;
	bindings.set("utf8Decode", Function::new(ctx.clone(), utf8_decode)?)?;

	let request_host = host.clone();
	bindings.set(
		"requestStart",
		Function::new(
			ctx.clone(),
			move |ctx: Ctx<'_>,
			      id: u32,
			      method: String,
			      url: String,
			      headers: Vec<Vec<String>>,
			      body: TypedArray<'_, u8>| {
				let headers = header_pairs(&ctx, headers)?;
				let request = HttpRequest { method, url, headers, body: copied_bytes(&body) };
				request_host.start_request(id, request);
				Ok::<_, rquickjs::Error>(())
			},
		)?,
	)?;
	url_bindings::install(ctx, &bindings)?;

	ctx.globals().set("__host", bindings)?;
	// A later script may use what an earlier one defined.
	let entrypoints: Object = ctx.eval(ENVIRONMENT)?;
	ctx.eval::<(), _>(EVENTS)?;
	ctx.eval::<(), _>(URL)?;
	let complete_request: Function = ctx.eval(FETCH)?;
	ctx.eval::<(), _>(INTL)?;
	ctx.globals().remove("__host")?;

	let deliver: Function = entrypoints.get("deliver")?;
	let fire_timer: Function = entrypoints.get("fireTimer")?;
	Ok(Entrypoints {
		deliver: Persistent::save(ctx, deliver),
		fire_timer: Persistent::save(ctx, fire_timer),
		complete_request: Persistent::save(ctx, complete_request),
	})
}

fn header_pairs(
	ctx: &Ctx<'_>,
	headers: Vec<Vec<String>>,
) -> rquickjs::Result<Vec<(String, String)>> {
	headers
		.into_iter()
		.map(|header| {
			<[String; 2]>::try_from(header)
				.map(|[name, value]| (name, value))
				.map_err(|_| Exception::throw_type(ctx, "a header is a name and a value"))
		})
		.collect()
}

/// The text `bytes` encode. Bytes that are not UTF-8 become U+FFFD, or fail the call when
/// the decoder is `fatal`.
fn utf8_decode(ctx: Ctx<'_>, bytes: TypedArray<'_, u8>, fatal: bool) -> rquickjs::Result<String> {
	let bytes = copied_bytes(&bytes);
	if !fatal {
		return Ok(String::from_utf8_lossy(&bytes).into_owned());
	}
	String::from_utf8(bytes)
		.map_err(|_| Exception::throw_type(&ctx, "The encoded data was not valid UTF-8"))
}

/// Copies the bytes into QuickJS's heap, where the script's memory limit counts them.
fn utf8_encode<'js>(ctx: Ctx<'js>, text: String) -> rquickjs::Result<TypedArray<'js, u8>> {
	TypedArray::new_copy(ctx, text.into_bytes())
}

/// The bytes `array` views, copied out of QuickJS's heap. A detached array has none.
#[allow(unsafe_code)]
fn copied_bytes(array: &TypedArray<'_, u8>) -> Vec<u8> {
	// SAFETY: the slice aliases memory QuickJS owns and is valid until JavaScript next
	// runs. It is copied here and dropped before this function returns, and no
	// JavaScript runs in between.
	let bytes = unsafe { array.as_bytes() };
	bytes.map(<[u8]>::to_vec).unwrap_or_default()
}
