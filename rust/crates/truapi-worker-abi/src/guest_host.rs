//! What a guest asks of the code that runs it.

use derive_more::TryFrom;

/// Severity of a line the worker logged.
///
/// Each has the number a wasm guest passes its `log` import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, TryFrom)]
#[try_from(repr)]
#[repr(u32)]
pub enum LogLevel {
	/// `console.debug`.
	Debug = 0,
	/// `console.log` and `console.info`.
	Info = 1,
	/// `console.warn`.
	Warn = 2,
	/// `console.error`, and errors the guest caught from the script.
	Error = 3,
}

/// Everything a guest uses outside its own JavaScript state.
///
/// A guest calls these from inside `Guest` methods, on the thread that
/// called them.
pub trait GuestHost {
	/// Take one frame the worker sent to the core.
	fn send_frame(&self, frame: &[u8]);

	/// The source of the module `name`, a path relative to the worker's folder.
	///
	/// `None` fails the import that asked for it.
	fn load_module(&self, name: &str) -> Option<Vec<u8>>;

	/// Schedule timer `id` to fire once, `delay_ms` milliseconds from now, replacing any
	/// earlier schedule for the same id.
	///
	/// The host fires it with `Guest::fire_timer`.
	fn set_timer(&self, id: u32, delay_ms: f64);

	/// Drop timer `id` so it never fires.
	fn clear_timer(&self, id: u32);

	/// Milliseconds on a clock that never goes backwards, for `performance.now`.
	fn now_ms(&self) -> f64;

	/// Fill `bytes`, at most 65,536 of them, with cryptographically secure random bytes.
	fn fill_random(&self, bytes: &mut [u8]);

	/// Take one line the worker logged.
	fn log(&self, level: LogLevel, message: &str);

	/// Hear that the entry module threw after awaiting at its top level.
	///
	/// The rest of the module never runs. `error` is the script's error.
	fn entry_failed(&self, error: &str);

	/// Whether the script must stop running now.
	///
	/// QuickJS asks while a script runs. Once this returns `true`, QuickJS ends the running
	/// script with an error the script cannot catch.
	fn should_interrupt(&self) -> bool;
}
