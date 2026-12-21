//! What a guest asks of the code that runs it.

/// Severity of a line the worker logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
	/// `console.debug`.
	Debug,
	/// `console.log` and `console.info`.
	Info,
	/// `console.warn`.
	Warn,
	/// `console.error`, and errors the guest caught from the script.
	Error,
}

/// A request a script made with `fetch`.
#[derive(Debug, PartialEq, Eq)]
pub struct HttpRequest {
	/// The method, such as `GET`.
	pub method: String,
	/// The absolute address the script asked for.
	pub url: String,
	/// Each header as a name in lower case and its value.
	pub headers: Vec<(String, String)>,
	/// The body, empty when the request has none.
	pub body: Vec<u8>,
}

/// The answer to an [`HttpRequest`].
#[derive(Debug, PartialEq, Eq)]
pub struct HttpResponse {
	/// The status code.
	pub status: u16,
	/// The reason phrase, which may be empty.
	pub status_text: String,
	/// Each header as a name and its value.
	pub headers: Vec<(String, String)>,
	/// The whole body.
	pub body: Vec<u8>,
	/// The address that answered, which differs from the request's after a redirect.
	pub url: String,
}

/// Why an [`HttpRequest`] got no response, in words the script's `fetch` rejects with.
#[derive(Debug, PartialEq, Eq)]
pub struct HttpFailure(pub String);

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

	/// Make `request` for the script, which knows it as `id`.
	///
	/// The host answers later with `Guest::complete_request`, and never from inside
	/// this call. It answers every request, including one the script stopped waiting for.
	fn start_request(&self, id: u32, request: HttpRequest);

	/// Whether the script must stop running now.
	///
	/// QuickJS asks while a script runs. Once this returns `true`, QuickJS ends the running
	/// script with an error the script cannot catch.
	fn should_interrupt(&self) -> bool;
}
