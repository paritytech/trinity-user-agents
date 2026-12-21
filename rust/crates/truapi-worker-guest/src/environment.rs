//! The raw host bindings, and the script that turns them into the worker's globals.

use std::rc::Rc;

use rquickjs::{Ctx, Exception, Function, Object, TypedArray};

use crate::{GuestHost, HttpRequest, LogLevel, TimeSettings, url_bindings};

/// The scripts that define the globals, in the order they run. A later one may use what
/// an earlier one defined.
const SCRIPTS: [&str; 5] = [
	include_str!("environment.js"),
	include_str!("events.js"),
	include_str!("url.js"),
	include_str!("fetch.js"),
	include_str!("intl.js"),
];

/// Most random bytes one call may ask for, the quota `crypto.getRandomValues` has on the
/// web. The bytes are produced outside the script's heap limit.
const MAX_RANDOM_BYTES: usize = 65536;

/// Give the script its globals. The script cannot access the bindings afterwards.
pub fn install<H: GuestHost + 'static>(
	ctx: &Ctx<'_>,
	host: &Rc<H>,
	time: &TimeSettings,
) -> rquickjs::Result<()> {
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
	for script in SCRIPTS {
		ctx.eval::<(), _>(script)?;
	}
	ctx.globals().remove("__host")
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
