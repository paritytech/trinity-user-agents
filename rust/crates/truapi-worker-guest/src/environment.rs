//! The raw host bindings, and the script that turns them into the worker's globals.

use std::rc::Rc;

use rquickjs::{Ctx, Exception, Function, Object, Persistent, TypedArray};

use truapi_worker_abi::{GuestHost, LogLevel};

const ENVIRONMENT: &str = include_str!("environment.js");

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
}

/// Give the script its globals. The script cannot access the bindings afterwards.
pub fn install<H: GuestHost + 'static>(
	ctx: &Ctx<'_>,
	host: &Rc<H>,
) -> rquickjs::Result<Entrypoints> {
	let bindings = Object::new(ctx.clone())?;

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
	bindings.set(
		"utf8Decode",
		Function::new(ctx.clone(), |bytes: TypedArray<'_, u8>| {
			String::from_utf8_lossy(&copied_bytes(&bytes)).into_owned()
		})?,
	)?;

	ctx.globals().set("__host", bindings)?;
	let entrypoints: Object = ctx.eval(ENVIRONMENT)?;
	let deliver: Function = entrypoints.get("deliver")?;
	let fire_timer: Function = entrypoints.get("fireTimer")?;
	Ok(Entrypoints {
		deliver: Persistent::save(ctx, deliver),
		fire_timer: Persistent::save(ctx, fire_timer),
	})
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
