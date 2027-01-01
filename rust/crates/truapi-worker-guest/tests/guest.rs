//! What a product worker's script finds and can do, observed through the host a guest
//! calls. The host here keeps modules, timers and the clock in memory, so no test waits
//! for real time or touches a file.

use std::{
	cell::{Cell, RefCell},
	collections::{BTreeMap, BTreeSet},
	rc::Rc,
	sync::mpsc,
	thread,
	time::Duration,
};

use rquickjs::{Context, Runtime};
use truapi_worker_abi::{
	GuestHost, GuestLimits, HttpFailure, HttpRequest, HttpResponse, LogLevel, StartError,
	TimeSettings,
};
use truapi_worker_guest::Guest;

/// How long a test waits for a guest that should return. Only a hang runs into it.
const HANG_GUARD: Duration = Duration::from_secs(60);

#[derive(Default)]
struct MemoryHost {
	modules: BTreeMap<&'static str, &'static str>,
	requested_modules: RefCell<Vec<String>>,
	frames: RefCell<Vec<Vec<u8>>>,
	logs: RefCell<Vec<(LogLevel, String)>>,
	entry_failures: RefCell<Vec<String>>,
	timers_due_ms: RefCell<BTreeMap<u32, f64>>,
	requests: RefCell<Vec<(u32, HttpRequest)>>,
	now_ms: Cell<f64>,
	interrupt_after_polls: Cell<Option<u32>>,
}

impl MemoryHost {
	/// The frames the script posted since the last call, each read as UTF-8.
	fn take_reports(&self) -> Vec<String> {
		let frames = self.frames.take();
		frames
			.into_iter()
			.map(|frame| String::from_utf8(frame).expect("a UTF-8 report"))
			.collect()
	}

	/// Move the clock forward by `by_ms`, firing each timer that comes due on the way, in
	/// the order they are due.
	fn advance(&self, guest: &Guest<Self>, by_ms: f64) {
		let target_ms = self.now_ms.get() + by_ms;
		loop {
			let next = self
				.timers_due_ms
				.borrow()
				.iter()
				.filter(|(_, due_ms)| **due_ms <= target_ms)
				.min_by(|earlier, later| earlier.1.total_cmp(later.1))
				.map(|(id, due_ms)| (*id, *due_ms));
			let Some((id, due_ms)) = next else { break };
			self.timers_due_ms.borrow_mut().remove(&id);
			self.now_ms.set(due_ms);
			guest.fire_timer(id);
		}
		self.now_ms.set(target_ms);
	}
}

impl GuestHost for MemoryHost {
	fn send_frame(&self, frame: &[u8]) {
		self.frames.borrow_mut().push(frame.to_vec());
	}

	fn load_module(&self, name: &str) -> Option<Vec<u8>> {
		self.requested_modules.borrow_mut().push(name.to_string());
		self.modules.get(name).map(|source| source.as_bytes().to_vec())
	}

	fn set_timer(&self, id: u32, delay_ms: f64) {
		self.timers_due_ms.borrow_mut().insert(id, self.now_ms.get() + delay_ms);
	}

	fn clear_timer(&self, id: u32) {
		self.timers_due_ms.borrow_mut().remove(&id);
	}

	fn now_ms(&self) -> f64 {
		self.now_ms.get()
	}

	fn fill_random(&self, bytes: &mut [u8]) {
		bytes.fill(7);
	}

	fn log(&self, level: LogLevel, message: &str) {
		self.logs.borrow_mut().push((level, message.to_string()));
	}

	fn start_request(&self, id: u32, request: HttpRequest) {
		self.requests.borrow_mut().push((id, request));
	}

	fn entry_failed(&self, error: &str) {
		self.entry_failures.borrow_mut().push(error.to_string());
	}

	fn should_interrupt(&self) -> bool {
		match self.interrupt_after_polls.get() {
			None => false,
			Some(0) => true,
			Some(polls_left) => {
				self.interrupt_after_polls.set(Some(polls_left - 1));
				false
			},
		}
	}
}

/// Send `text` as a frame of UTF-8 bytes, for checks reported from JavaScript.
const REPORT: (&str, &str) = (
	"report.js",
	"export const report = (text) => __HOST_API_TRANSPORT__.postMessage(new TextEncoder().encode(String(text)));",
);

fn limits() -> GuestLimits {
	GuestLimits { heap_bytes: 32 << 20, stack_bytes: 1 << 20 }
}

/// A device in Berlin that counts the hours of a day to 24, or as twice twelve.
fn device_time(hour12: bool) -> TimeSettings {
	TimeSettings { time_zone: "Europe/Berlin".to_string(), hour12 }
}

/// Start a guest whose folder holds `modules`, with `worker.js` as entry.
fn try_start(
	modules: &[(&'static str, &'static str)],
	limits: &GuestLimits,
) -> (Rc<MemoryHost>, Result<Guest<MemoryHost>, StartError>) {
	let host =
		Rc::new(MemoryHost { modules: modules.iter().copied().collect(), ..MemoryHost::default() });
	let started = Guest::start(host.clone(), limits, &device_time(false), "worker.js");
	(host, started)
}

fn start(modules: &[(&'static str, &'static str)]) -> (Rc<MemoryHost>, Guest<MemoryHost>) {
	let (host, started) = try_start(modules, &limits());
	(host, started.expect("the worker starts"))
}

/// Run `work` on a thread of its own and return its result, failing instead of hanging
/// when a guest that should have been stopped keeps running.
fn within_hang_guard<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
	let (results, received) = mpsc::channel();
	thread::spawn(move || {
		let _ = results.send(work());
	});
	received.recv_timeout(HANG_GUARD).expect("the guest returns to its host")
}

/// `getClientSync()` in `@parity/truapi` talks to the core only through
/// `__HOST_API_TRANSPORT__`, so frames delivered by the host must reach its subscriber
/// and what it posts must reach the host, across module imports.
#[test]
fn frames_flow_through_the_host_transport_across_module_imports() {
	let (host, guest) = start(&[
		("lib/reverse.js", "export const reverse = (bytes) => Uint8Array.from(bytes).reverse();"),
		(
			"worker.js",
			r#"
			import { reverse } from "./lib/reverse.js";
			const transport = globalThis.__HOST_API_TRANSPORT__;
			transport.subscribe((frame) => transport.postMessage(reverse(frame)));
			"#,
		),
	]);

	guest.deliver_frame(vec![1, 2, 3]);

	assert_eq!(host.frames.take(), [vec![3, 2, 1]]);
}

/// The published client reads the transport from `window` and uses it only when it has
/// every `HostTransport` method. Without one of them the product has no host.
#[test]
fn the_transport_has_the_shape_the_client_looks_for() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const transport = globalThis.__HOST_API_TRANSPORT__;
			const statuses = [];
			transport.subscribeConnectionStatus((status) => statuses.push(status));
			report(JSON.stringify({
				onWindow: window.__HOST_API_TRANSPORT__ === transport,
				window: window === globalThis,
				methods: ["postMessage", "subscribe", "subscribeReset", "prepare", "subscribeConnectionStatus"]
					.filter((name) => typeof transport[name] === "function"),
				prepared: transport.prepare({}) instanceof Promise,
				statuses,
			}));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[
			r#"{"onWindow":true,"window":true,"methods":["postMessage","subscribe","subscribeReset","prepare","subscribeConnectionStatus"],"prepared":true,"statuses":["connected"]}"#
		]
	);
}

/// The core sends frames from the moment the worker starts, and an entry that subscribes
/// after awaiting at its top level misses the ones that come before. The request in a
/// missed frame is never answered, so the host has to be told it was dropped.
#[test]
fn a_frame_the_script_has_no_subscriber_for_is_dropped_with_a_warning() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			await new Promise((waited) => setTimeout(waited, 10));
			globalThis.__HOST_API_TRANSPORT__.subscribe((frame) => report(`frame ${frame[0]}`));
			"#,
		),
	]);

	guest.deliver_frame(vec![1]);
	host.advance(&guest, 10.0);
	guest.deliver_frame(vec![2]);

	assert_eq!(
		(host.take_reports(), host.logs.take()),
		(
			vec!["frame 2".to_string()],
			vec![(
				LogLevel::Warn,
				"a frame was dropped: the script has no subscriber on the transport".to_string()
			)]
		)
	);
}

/// A client rebuilds its connection by subscribing again, and stops listening by
/// unsubscribing. A frame must reach only the listener that is current.
#[test]
fn a_later_subscriber_replaces_the_earlier_and_unsubscribing_ends_delivery() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const transport = globalThis.__HOST_API_TRANSPORT__;
			transport.subscribe(() => report("earlier"));
			const unsubscribe = transport.subscribe((frame) => {
				report(`later ${frame[0]}`);
				if (frame[0] === 1) unsubscribe();
			});
			"#,
		),
	]);

	for frame in [0, 1, 2] {
		guest.deliver_frame(vec![frame]);
	}

	assert_eq!(host.take_reports(), ["later 0", "later 1"]);
}

/// A frame is often a view into a larger buffer, as a codec's output is, and only the
/// bytes of the view belong to the frame.
#[test]
fn a_frame_posted_as_a_view_carries_only_the_bytes_of_the_view() {
	let (host, _guest) = start(&[(
		"worker.js",
		r#"
		const transport = globalThis.__HOST_API_TRANSPORT__;
		const buffer = Uint8Array.of(9, 1, 2, 3, 9).buffer;
		transport.postMessage(new Uint8Array(buffer, 1, 3));
		transport.postMessage(new DataView(buffer, 3, 2));
		transport.postMessage(buffer);
		"#,
	)]);

	assert_eq!(host.frames.take(), [vec![1, 2, 3], vec![3, 9], vec![9, 1, 2, 3, 9]]);
}

/// The host reads a posted frame straight out of the script's memory, so a view whose
/// buffer was shrunk or handed away from under it must post nothing instead of the bytes
/// that now lie past its end.
#[test]
fn a_view_that_lost_its_bytes_posts_an_empty_frame() {
	let (host, _guest) = start(&[(
		"worker.js",
		r#"
		const transport = globalThis.__HOST_API_TRANSPORT__;
		const resizable = new ArrayBuffer(8, { maxByteLength: 16 });
		const shrunk = new Uint8Array(resizable, 0, 8).fill(1);
		resizable.resize(2);
		transport.postMessage(shrunk);
		const moved = new Uint8Array(8).fill(2);
		moved.buffer.transfer();
		transport.postMessage(moved);
		"#,
	)]);

	assert_eq!(host.frames.take(), [Vec::<u8>::new(), Vec::new()]);
}

/// A worker reads only its own folder, and a worker bundles its dependencies. A
/// specifier that names anything else fails the start without the host being asked for
/// it, so no host can serve it by mistake.
#[test]
fn an_import_that_names_nothing_in_the_folder_fails_the_start_unasked() {
	for entry in [r#"import "../secret.js";"#, r#"import "react";"#] {
		let (host, started) = try_start(&[("worker.js", entry)], &limits());

		let failure = started.err();
		assert!(
			matches!(failure, Some(StartError::Entry(_))),
			"`{entry}` must fail the start as an entry error, got {failure:?}"
		);
		assert_eq!(host.requested_modules.take(), ["worker.js"]);
	}
}

/// The core retries a worker that fails to start and reports why, so a script that
/// throws while loading must come back as a failed start carrying the script's error.
#[test]
fn an_entry_that_throws_fails_the_start_with_its_error() {
	let (host, started) =
		try_start(&[("worker.js", r#"throw new Error("no configuration");"#)], &limits());

	let failure = started.err();
	assert!(
		matches!(&failure, Some(StartError::Entry(error)) if error.contains("no configuration")),
		"the start must fail with the script's own error, got {failure:?}"
	);
	assert_eq!(host.logs.take(), [], "the failed start already carries the error");
}

/// An entry that throws after a top-level `await` left the rest of the module unrun. The
/// host hears of it once, and not as a rejection nobody handled.
#[test]
fn an_entry_that_throws_after_a_top_level_await_tells_the_host() {
	let (host, guest) = start(&[(
		"worker.js",
		r#"
		await new Promise((waited) => setTimeout(waited, 10));
		throw new Error("bad stored state");
		"#,
	)]);

	host.advance(&guest, 10.0);

	let failures = host.entry_failures.take();
	assert!(
		matches!(failures.as_slice(), [error] if error.contains("bad stored state")),
		"the host must hear the entry's error once, got {failures:?}"
	);
	assert_eq!(host.logs.take(), [], "the host already has the error");
}

/// An entry may wait at its top level for as long as it likes, and one that then finishes
/// is a worker like any other.
#[test]
fn an_entry_that_finishes_after_a_top_level_await_keeps_running() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			await new Promise((waited) => setTimeout(waited, 10));
			globalThis.__HOST_API_TRANSPORT__.subscribe((frame) => report(`frame ${frame[0]}`));
			"#,
		),
	]);

	host.advance(&guest, 10.0);
	guest.deliver_frame(vec![7]);

	assert_eq!(
		(host.take_reports(), host.entry_failures.take(), host.logs.take()),
		(vec!["frame 7".to_string()], vec![], vec![])
	);
}

#[test]
fn an_entry_outside_the_folder_is_refused() {
	let host = Rc::new(MemoryHost::default());

	let started = Guest::start(host.clone(), &limits(), &device_time(false), "../worker.js");

	assert_eq!(started.err(), Some(StartError::InvalidEntry));
}

/// One failing handler must not end the worker. The error reaches the log and the worker
/// handles the next frame.
#[test]
fn a_handler_that_throws_is_logged_and_the_worker_keeps_running() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			globalThis.__HOST_API_TRANSPORT__.subscribe((frame) => {
				if (frame[0] === 0) throw new Error("bad frame");
				report("handled");
			});
			"#,
		),
	]);

	guest.deliver_frame(vec![0]);
	guest.deliver_frame(vec![1]);

	assert_eq!(host.take_reports(), ["handled"]);
	let logs = host.logs.take();
	assert!(
		matches!(logs.as_slice(), [(LogLevel::Error, line)] if line.contains("bad frame")),
		"the thrown error must be the one error line, got {logs:?}"
	);
}

#[test]
fn timers_fire_in_due_order_and_a_cleared_timer_never_fires() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			setTimeout(() => report("second"), 40);
			setTimeout(() => report("first"), 10);
			const cleared = setTimeout(() => report("cleared"), 20);
			clearTimeout(cleared);
			setTimeout((label) => report(label), 70, "third");
			"#,
		),
	]);

	host.advance(&guest, 100.0);

	assert_eq!(host.take_reports(), ["first", "second", "third"]);
}

#[test]
fn an_interval_repeats_until_it_is_cleared() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			let ticks = 0;
			const interval = setInterval(() => {
				report(`${++ticks} at ${performance.now()}`);
				if (ticks === 3) clearInterval(interval);
			}, 10);
			"#,
		),
	]);

	host.advance(&guest, 100.0);

	assert_eq!(host.take_reports(), ["1 at 10", "2 at 20", "3 at 30"]);
}

/// A callback queued as a microtask runs after the code that queued it and before the
/// worker handles anything else, which is what libraries batch on.
#[test]
fn a_microtask_runs_after_its_turn_and_before_the_next_frame() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			globalThis.__HOST_API_TRANSPORT__.subscribe((frame) => {
				queueMicrotask(() => report(`microtask ${frame[0]}`));
				report(`handler ${frame[0]}`);
			});
			"#,
		),
	]);

	guest.deliver_frame(vec![0]);
	guest.deliver_frame(vec![1]);

	assert_eq!(host.take_reports(), ["handler 0", "microtask 0", "handler 1", "microtask 1"]);
}

/// An error thrown in a microtask has no caller left to catch it. A browser reports it,
/// and a worker whose host never hears of it fails without a trace.
#[test]
fn an_error_thrown_in_a_microtask_is_logged_and_the_worker_keeps_running() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			globalThis.__HOST_API_TRANSPORT__.subscribe((frame) => {
				if (frame[0] === 0) queueMicrotask(() => { throw new Error("lost in a microtask"); });
				else report("handled");
			});
			"#,
		),
	]);

	guest.deliver_frame(vec![0]);
	guest.deliver_frame(vec![1]);

	assert_eq!(host.take_reports(), ["handled"]);
	let logs = host.logs.take();
	assert!(
		matches!(
			logs.as_slice(),
			[(LogLevel::Error, line)] if line.contains("lost in a microtask")
		),
		"the error must be the one error line, got {logs:?}"
	);
}

/// A script that queues something it cannot call has made a mistake, and the call that
/// made it must throw. Otherwise the error appears later, as a failed promise job.
#[test]
fn queueing_a_microtask_that_is_not_a_function_throws() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			try {
				queueMicrotask("not a function");
				report("queued");
			} catch (error) {
				report(error.name);
			}
			"#,
		),
	]);

	assert_eq!((host.take_reports(), host.logs.take()), (vec!["TypeError".to_string()], vec![]));
}

/// A promise that rejects with no handler is how most asynchronous failures in a product
/// end. The log is the only place such a failure can be seen, and the worker keeps
/// running.
#[test]
fn a_rejection_no_handler_takes_is_logged_and_the_worker_keeps_running() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			globalThis.__HOST_API_TRANSPORT__.subscribe(async (frame) => {
				if (frame[0] === 0) throw new Error("lost failure");
				report("handled");
			});
			"#,
		),
	]);

	guest.deliver_frame(vec![0]);
	guest.deliver_frame(vec![1]);

	assert_eq!(host.take_reports(), ["handled"]);
	let logs = host.logs.take();
	assert!(
		matches!(
			logs.as_slice(),
			[(LogLevel::Error, line)]
				if line.starts_with("unhandled promise rejection") && line.contains("lost failure")
		),
		"the rejection must be the one error line, got {logs:?}"
	);
}

/// Describing a rejection reads the error's message, which a script can make a getter.
/// A promise that getter rejects must not outlive the report, because QuickJS cannot end
/// a runtime while the guest still holds one of its values.
#[test]
fn a_rejection_made_while_another_is_reported_does_not_outlive_the_guest() {
	let (host, guest) = start(&[(
		"worker.js",
		r#"
		const failure = new Error("first");
		Object.defineProperty(failure, "message", {
			get() {
				Promise.reject(new Error("made while reporting"));
				return "read by the report";
			},
		});
		Promise.reject(failure);
		"#,
	)]);

	drop(guest);

	let logs = host.logs.take();
	assert!(
		matches!(logs.as_slice(), [(LogLevel::Error, line)] if line.contains("read by the report")),
		"only the first rejection is reported, got {logs:?}"
	);
}

/// A script may attach its handler after the promise has rejected, as long as it does so
/// before the turn ends. Reporting such a rejection would fill the log with failures the
/// product dealt with.
#[test]
fn a_rejection_handled_before_its_turn_ends_is_not_logged() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const failed = Promise.reject(new Error("dealt with"));
			queueMicrotask(() => failed.catch((error) => report(error.message)));
			"#,
		),
	]);

	assert_eq!((host.take_reports(), host.logs.take()), (vec!["dealt with".to_string()], vec![]));
}

/// The heap limit is a recoverable error for the script, not the end of the worker.
#[test]
fn the_heap_limit_throws_an_error_the_script_can_catch_and_the_worker_keeps_running() {
	let (host, started) = try_start(
		&[
			REPORT,
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				const chunks = [];
				try {
					for (;;) chunks.push(new Uint8Array(1 << 20));
				} catch (error) {
					chunks.length = 0;
					report(error instanceof Error ? "caught" : "not an error");
				}
				globalThis.__HOST_API_TRANSPORT__.subscribe(() => report("still running"));
				"#,
			),
		],
		&GuestLimits { heap_bytes: 8 << 20, ..limits() },
	);
	let guest = started.expect("the worker starts");

	guest.deliver_frame(vec![0]);

	assert_eq!(host.take_reports(), ["caught", "still running"]);
}

/// Bytes the environment gives the script count against the heap limit like any other
/// allocation. Otherwise a script could hold memory the limit does not count.
#[test]
fn encoded_text_counts_against_the_heap_limit() {
	let (host, _started) = try_start(
		&[
			REPORT,
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				const megabyte = "x".repeat(1 << 20);
				const kept = [];
				let outcome = "kept 64 MiB under an 8 MiB limit";
				try {
					for (let i = 0; i < 64; i++) kept.push(new TextEncoder().encode(megabyte));
				} catch (error) {
					kept.length = 0;
					outcome = "refused";
				}
				report(outcome);
				"#,
			),
		],
		&GuestLimits { heap_bytes: 8 << 20, ..limits() },
	);

	assert_eq!(host.take_reports(), ["refused"]);
}

fn global_names(context: &Context) -> BTreeSet<String> {
	let names: Vec<String> = context
		.with(|ctx| ctx.eval("Object.getOwnPropertyNames(globalThis)"))
		.expect("the global object lists its properties");
	names.into_iter().collect()
}

/// Every native host gives a worker the same globals. A name that appears here is one
/// more thing product code can reach: the web APIs, the transport, `window` as a second
/// name for the global object, and the two functions the guest calls to deliver a frame
/// and fire a timer. The raw host bindings must not appear.
#[test]
fn the_environment_adds_these_globals_to_quickjs_and_no_other() {
	let runtime = Runtime::new().expect("a QuickJS runtime");
	let bare = Context::full(&runtime).expect("a QuickJS context");
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			report(Object.getOwnPropertyNames(globalThis).join(" "));
			"#,
		),
	]);

	let reports = host.take_reports();
	let in_a_worker: BTreeSet<String> = reports.concat().split(' ').map(str::to_string).collect();
	let added: Vec<String> = in_a_worker.difference(&global_names(&bare)).cloned().collect();

	assert_eq!(
		added,
		[
			"AbortController",
			"AbortSignal",
			"ApiUnavailableError",
			"Event",
			"EventSource",
			"EventTarget",
			"Headers",
			"Intl",
			"Request",
			"Response",
			"TextDecoder",
			"TextEncoder",
			"URL",
			"URLSearchParams",
			"WebSocket",
			"XMLHttpRequest",
			"__HOST_API_TRANSPORT__",
			"clearInterval",
			"clearTimeout",
			"console",
			"crypto",
			"fetch",
			"setInterval",
			"setTimeout",
			"window",
		]
	);
}

/// A library that finds `window` takes the worker for a page and guards each page API
/// with `typeof` before it uses one. The APIs a worker lacks must fail that guard. A
/// socket throws an error that names it.
#[test]
fn page_apis_are_undefined_and_a_socket_throws_an_error_that_names_it() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const attempt = (api, use) => {
				try {
					use();
					return "allowed";
				} catch (error) {
					return `${error.name}, ${error.message.includes(api) ? "names it" : "unnamed"}`;
				}
			};
			report(JSON.stringify({
				socket: [typeof WebSocket, attempt("WebSocket", () => new WebSocket("wss://example.com"))],
				document: typeof document,
				localStorage: typeof localStorage,
				sessionStorage: typeof sessionStorage,
				indexedDB: typeof indexedDB,
				WebAssembly: typeof WebAssembly,
			}));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[
			r#"{"socket":["function","ApiUnavailableError, names it"],"document":"undefined","localStorage":"undefined","sessionStorage":"undefined","indexedDB":"undefined","WebAssembly":"undefined"}"#
		]
	);
}

/// Random bytes come from the host and fill exactly the view the script passed. The host
/// produces them outside the script's heap limit, so one call must not be able to ask
/// for an unbounded amount.
#[test]
fn random_values_fill_the_view_from_the_host_up_to_the_web_quota() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const bytes = new Uint8Array(6);
			const returned = crypto.getRandomValues(new Uint8Array(bytes.buffer, 2, 3));
			let pastQuota = "allowed";
			try {
				crypto.getRandomValues(new Uint8Array(65537));
			} catch (error) {
				pastQuota = error.name;
			}
			report(JSON.stringify({ bytes: Array.from(bytes), returned: Array.from(returned), pastQuota }));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[r#"{"bytes":[0,0,7,7,7,0],"returned":[7,7,7],"pastQuota":"RangeError"}"#]
	);
}

#[test]
fn console_lines_reach_the_host_with_their_level() {
	let (host, _guest) = start(&[(
		"worker.js",
		r#"
		console.debug("detail");
		console.log("plain");
		console.info("note");
		console.warn("low", { battery: 5 });
		console.error("failed", 3);
		"#,
	)]);

	let expected = [
		(LogLevel::Debug, "detail"),
		(LogLevel::Info, "plain"),
		(LogLevel::Info, "note"),
		(LogLevel::Warn, r#"low {"battery":5}"#),
		(LogLevel::Error, "failed 3"),
	];
	assert_eq!(host.logs.take(), expected.map(|(level, line)| (level, line.to_string())));
}

/// The client encodes and decodes every string on the wire with these two, and decodes
/// from views into a frame.
#[test]
fn text_round_trips_through_the_encoder_and_decoder() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const encoded = new TextEncoder().encode("héllo €");
			const framed = new Uint8Array(encoded.length + 2);
			framed.set(encoded, 1);
			const decoder = new TextDecoder();
			report(JSON.stringify({
				bytes: encoded.length,
				whole: decoder.decode(encoded),
				view: decoder.decode(framed.subarray(1, 1 + encoded.length)),
				buffer: decoder.decode(encoded.slice().buffer),
				nothing: decoder.decode(),
			}));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[r#"{"bytes":10,"whole":"héllo €","view":"héllo €","buffer":"héllo €","nothing":""}"#]
	);
}

/// A string cut in the middle of a surrogate pair is logged and encoded in a browser,
/// with U+FFFD for the half, so a worker passes on text it was sent without checking it.
#[test]
fn half_a_surrogate_pair_is_logged_and_encoded_as_the_replacement_character() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			console.log("x\ud800y");
			report(new TextEncoder().encode("x\ud800y").join(" "));
			"#,
		),
	]);

	assert_eq!(
		(host.logs.take(), host.take_reports()),
		(vec![(LogLevel::Info, "x\u{fffd}y".to_string())], vec!["120 239 191 189 121".to_string()])
	);
}

/// A decoder made `fatal` is how a product tells text from other bytes, so bytes that
/// are not UTF-8 must throw there and only there. A label the decoder cannot honour must
/// not decode as UTF-8 in silence.
#[test]
fn a_fatal_decoder_rejects_bytes_that_are_not_utf8() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const outcome = (work) => {
				try {
					return work();
				} catch (error) {
					return error.name;
				}
			};
			const broken = new Uint8Array([0x68, 0xff, 0x69]);
			const marked = new Uint8Array([0xef, 0xbb, 0xbf, 0x68, 0x69]);
			report(JSON.stringify({
				lossy: new TextDecoder().decode(broken),
				fatal: outcome(() => new TextDecoder("utf-8", { fatal: true }).decode(broken)),
				fatalValid: new TextDecoder("UTF8", { fatal: true }).decode(marked),
				keptMark: new TextDecoder("utf-8", { ignoreBOM: true }).decode(marked).length,
				otherLabel: new TextDecoder(" x-unicode20utf8 ").decode(marked),
				latin1: outcome(() => new TextDecoder("latin1")),
			}));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[
			r#"{"lossy":"h�i","fatal":"TypeError","fatalValid":"hi","keptMark":3,"otherLabel":"hi","latin1":"RangeError"}"#
		]
	);
}

/// Products check and take apart the addresses they are configured with, and a parser
/// that reads a host differently from the standard would send them to another one.
#[test]
fn a_url_has_the_parts_the_url_standard_gives_it() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const outcome = (work) => {
				try {
					return work();
				} catch (error) {
					return error.name;
				}
			};
			const url = new URL("HTTPS://user:pw@Example.COM:443/a/./b/../c d?q=1 2#top");
			const parts = ["href", "origin", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash"];
			report(JSON.stringify({
				parts: parts.map((part) => url[part]),
				json: JSON.stringify({ url }),
				relative: new URL("../x?y", "wss://node.example:9944/rpc/v1").href,
				socketOrigin: new URL("wss://node.example:9944/rpc").origin,
				trickyHost: new URL("https://good.example\\@evil.example/").hostname,
				noBase: outcome(() => new URL("/path")),
				canParse: [URL.canParse("/path"), URL.canParse("/path", "https://example.com")],
			}));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[concat!(
			r##"{"parts":["https://user:pw@example.com/a/c%20d?q=1%202#top","https://example.com","https:","user","pw","##,
			r##""example.com","example.com","","/a/c%20d","?q=1%202","#top"],"##,
			r##""json":"{\"url\":\"https://user:pw@example.com/a/c%20d?q=1%202#top\"}","##,
			r#""relative":"wss://node.example:9944/x?y","socketOrigin":"wss://node.example:9944","#,
			r#""trickyHost":"good.example","noBase":"TypeError","canParse":[false,true]}"#
		)]
	);
}

/// A URL and its `searchParams` are two views of one query. A change through either must
/// show in the other, or a product sends a request to the address it had before.
#[test]
fn a_url_and_its_search_params_stay_in_step() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const url = new URL("https://example.com/path?a=1&b=2");
			const params = url.searchParams;
			params.set("a", "x y");
			params.append("c", "é&=");
			const afterParams = url.href;
			url.search = "?z=9";
			const afterSearch = [...params];
			url.port = "8443";
			url.port = "not a port";
			url.hash = "frag";
			params.delete("z");
			report(JSON.stringify({ afterParams, afterSearch, final: url.href, same: url.searchParams === params }));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[concat!(
			r#"{"afterParams":"https://example.com/path?a=x+y&b=2&c=%C3%A9%26%3D","afterSearch":[["z","9"]],"#,
			r##""final":"https://example.com:8443/path#frag","same":true}"##
		)]
	);
}

/// Query strings are built from a record, a string or pairs, and read back by name. The
/// encoding is the form encoding servers expect, with a space as `+`.
#[test]
fn search_params_read_and_write_form_encoded_queries() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const fromRecord = new URLSearchParams({ sentry_version: "7", client: "a b/1.0" });
			const fromText = new URLSearchParams("?tag=one&tag=two&empty=&plus=a+b%26c");
			const fromPairs = new URLSearchParams([["b", "2"], ["a", "1"], ["b", "3"]]);
			fromPairs.set("b", "only");
			fromPairs.sort();
			const seen = [];
			fromText.forEach((value, name) => seen.push(`${name}=${value}`));
			report(JSON.stringify({
				record: fromRecord.toString(),
				tags: fromText.getAll("tag"),
				first: fromText.get("tag"),
				missing: fromText.get("absent"),
				has: [fromText.has("empty"), fromText.has("tag", "three")],
				seen,
				size: fromText.size,
				pairs: [...fromPairs],
				keys: [...fromPairs.keys()],
			}));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[concat!(
			r#"{"record":"sentry_version=7&client=a+b%2F1.0","tags":["one","two"],"first":"one","missing":null,"#,
			r#""has":[true,false],"seen":["tag=one","tag=two","empty=","plus=a b&c"],"size":4,"#,
			r#""pairs":[["a","1"],["b","only"]],"keys":["a","b"]}"#
		)]
	);
}

/// Cancelling is how a product stops work it no longer needs. A signal aborts once, tells
/// every listener, and carries the reason a caller rethrows.
#[test]
fn an_abort_controller_aborts_its_signal_once_with_a_reason() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const controller = new AbortController();
			const { signal } = controller;
			const heard = [];
			let kept;
			signal.onabort = (event) => {
				kept = event;
				heard.push(`onabort on signal: ${event.target === signal && event.currentTarget === signal}`);
				throw new Error("handler failed");
			};
			signal.addEventListener("abort", (event) => heard.push(`${event.type} on signal: ${event.target === signal}`));
			const before = signal.aborted;
			controller.abort();
			controller.abort(new Error("again"));
			let thrown;
			try {
				signal.throwIfAborted();
			} catch (error) {
				thrown = [error instanceof DOMException, error instanceof Error, error.name, error.code];
			}
			const preset = AbortSignal.abort("stop");
			const either = AbortSignal.any([new AbortController().signal, preset]);
			const later = new AbortController();
			const followsLater = AbortSignal.any([new AbortController().signal, later.signal]);
			const pending = followsLater.aborted;
			later.abort("late");
			report(JSON.stringify({
				before,
				after: signal.aborted,
				heard,
				afterDispatch: kept.currentTarget,
				thrown,
				preset: preset.reason,
				either: either.reason,
				followsLater: [pending, followsLater.reason],
			}));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[concat!(
			r#"{"before":false,"after":true,"heard":["onabort on signal: true","abort on signal: true"],"afterDispatch":null,"#,
			r#""thrown":[true,true,"AbortError",20],"preset":"stop","either":"stop","followsLater":[false,"late"]}"#
		)]
	);
}

/// A timeout signal is a deadline on the worker's own timers, so it aborts when the host
/// fires the timer and not before.
#[test]
fn a_timeout_signal_aborts_when_its_timer_fires() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const signal = AbortSignal.timeout(500);
			signal.addEventListener("abort", () => report(`aborted: ${signal.reason.name}`));
			report(`pending: ${signal.aborted}`);
			"#,
		),
	]);

	host.advance(&guest, 499.0);
	assert_eq!(host.take_reports(), ["pending: false"]);
	host.advance(&guest, 1.0);
	assert_eq!(host.take_reports(), ["aborted: TimeoutError"]);
}

/// Listeners are how libraries in one worker share an event source. One that throws, or
/// one that was removed or asked for a single event, must not change what the others hear.
#[test]
fn an_event_reaches_each_listener_that_is_still_registered() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const target = new EventTarget();
			const heard = [];
			const removed = () => heard.push("removed");
			const guard = new AbortController();
			target.addEventListener("tick", () => heard.push("always"));
			target.addEventListener("tick", () => heard.push("once"), { once: true });
			target.addEventListener("tick", removed);
			target.addEventListener("tick", () => heard.push("until aborted"), { signal: guard.signal });
			target.addEventListener("tick", () => { throw new Error("listener failed"); });
			target.addEventListener("tick", { handleEvent: () => heard.push("object") });
			target.addEventListener("tick", () => heard.push("already aborted"), { signal: AbortSignal.abort() });
			target.removeEventListener("tick", removed);
			target.dispatchEvent(new Event("tick"));
			guard.abort();
			target.dispatchEvent(new Event("tick"));
			target.dispatchEvent(new Event("other"));
			const cancelable = new Event("tick", { cancelable: true });
			target.addEventListener("tick", (event) => {
				event.preventDefault();
				event.stopImmediatePropagation();
			});
			target.addEventListener("tick", () => heard.push("after the stop"));
			report(JSON.stringify({ heard, notCanceled: target.dispatchEvent(cancelable) }));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[
			r#"{"heard":["always","once","until aborted","object","always","object","always","object"],"notCanceled":false}"#
		]
	);
	let logged: Vec<LogLevel> = host.logs.take().into_iter().map(|(level, _)| level).collect();
	assert_eq!(logged, [LogLevel::Error, LogLevel::Error, LogLevel::Error]);
}

/// Base64 carries keys and payloads between a product and its services, where one wrong
/// byte or an accepted malformed string is a corrupted value.
#[test]
fn base64_round_trips_every_byte_and_refuses_what_is_malformed() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const outcome = (work) => {
				try {
					return work();
				} catch (error) {
					return error.name;
				}
			};
			const everyByte = String.fromCharCode(...Array.from({ length: 256 }, (_, byte) => byte));
			report(JSON.stringify({
				lengths: ["", "f", "fo", "foo", "foob"].map(btoa),
				roundTrip: atob(btoa(everyByte)) === everyByte,
				decoded: [atob("Zm9vYg=="), atob("Zm9vYg"), atob(" Zm9v\nYg== ")],
				wide: outcome(() => btoa("€")),
				malformed: ["Zm9vY", "Zm9v*g==", "Zg==="].map((text) => outcome(() => atob(text))),
			}));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[concat!(
			r#"{"lengths":["","Zg==","Zm8=","Zm9v","Zm9vYg=="],"roundTrip":true,"decoded":["foob","foob","foob"],"#,
			r#""wide":"InvalidCharacterError","malformed":["InvalidCharacterError","InvalidCharacterError","InvalidCharacterError"]}"#
		)]
	);
}

fn response(status: u16, body: &str, url: &str) -> HttpResponse {
	HttpResponse {
		status,
		status_text: "Status".to_string(),
		headers: vec![("Content-Type".to_string(), "application/json".to_string())],
		body: body.as_bytes().to_vec(),
		url: url.to_string(),
	}
}

/// A request leaves the worker as the script described it, and the answer the host
/// brings back later is the response the script awaits. Nothing of it may be lost on
/// either way, since this is how a product talks to its services.
#[test]
fn fetch_hands_the_request_to_the_host_and_resolves_with_its_answer() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const answer = await fetch("https://api.example/v1/items?page=2", {
				method: "post",
				headers: { "X-Token": " abc ", Accept: "application/json" },
				body: JSON.stringify({ name: "é" }),
			});
			const copy = answer.clone();
			report(JSON.stringify({
				ok: answer.ok,
				status: answer.status,
				statusText: answer.statusText,
				type: answer.headers.get("content-type"),
				url: answer.url,
				redirected: answer.redirected,
				json: await answer.json(),
				used: [answer.bodyUsed, copy.bodyUsed],
				copy: await copy.text(),
			}));
			"#,
		),
	]);

	let headers = [
		("accept", "application/json"),
		("content-type", "text/plain;charset=UTF-8"),
		("x-token", "abc"),
	];
	let sent = HttpRequest {
		method: "POST".to_string(),
		url: "https://api.example/v1/items?page=2".to_string(),
		headers: headers.map(|(name, value)| (name.to_string(), value.to_string())).to_vec(),
		body: r#"{"name":"é"}"#.as_bytes().to_vec(),
	};
	assert_eq!(host.requests.take(), [(1, sent)]);
	assert_eq!(host.take_reports(), [""; 0]);

	guest.complete_request(1, Ok(response(201, r#"{"id":7}"#, "https://cdn.example/v1/items")));
	assert_eq!(
		host.take_reports(),
		[concat!(
			r#"{"ok":true,"status":201,"statusText":"Status","type":"application/json","#,
			r#""url":"https://cdn.example/v1/items","redirected":true,"json":{"id":7},"#,
			r#""used":[true,false],"copy":"{\"id\":7}"}"#
		)]
	);
}

/// A request the host could not make rejects, as a failed request does on the web, and
/// an answer with an error status still resolves. A product tells the two apart to
/// decide whether to retry.
#[test]
fn a_failed_request_rejects_and_an_error_status_resolves() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const outcome = (url) => fetch(url).then(
				(answer) => `${answer.status} ok=${answer.ok}`,
				(error) => `${error.name}: ${error.message}`,
			);
			Promise.all([outcome("https://down.example/"), outcome("https://denied.example/")])
				.then((outcomes) => report(JSON.stringify(outcomes)));
			"#,
		),
	]);

	guest.complete_request(2, Ok(response(403, "", "https://denied.example/")));
	guest.complete_request(1, Err(HttpFailure("the host is unreachable".to_string())));
	guest.complete_request(1, Ok(response(200, "", "https://down.example/")));

	assert_eq!(
		host.take_reports(),
		[r#"["TypeError: fetch failed: the host is unreachable","403 ok=false"]"#]
	);
}

/// A server answers with what it likes: a status no script could construct a response
/// with, a header name that is not one, no body. The script must still get a response,
/// because a `fetch` that never settles stalls whatever awaits it.
#[test]
fn a_response_no_script_could_construct_still_resolves() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const answer = await fetch("https://odd.example/");
			report(JSON.stringify({
				status: answer.status,
				ok: answer.ok,
				headers: [...answer.headers],
				text: await answer.text(),
			}));
			"#,
		),
	]);

	let odd = HttpResponse {
		status: 999,
		headers: vec![
			("bad name".to_string(), "1".to_string()),
			("x-kept".to_string(), "2".to_string()),
		],
		..response(200, "", "https://odd.example/")
	};
	guest.complete_request(1, Ok(odd));

	assert_eq!(
		host.take_reports(),
		[r#"{"status":999,"ok":false,"headers":[["x-kept","2"]],"text":""}"#]
	);
}

/// Aborting is how a product gives up on a request. The script stops waiting at once,
/// and the answer that still arrives changes nothing. A signal aborted beforehand
/// makes no request at all.
#[test]
fn aborting_a_request_rejects_it_and_its_late_answer_changes_nothing() {
	let (host, guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const describe = (error) => `${error.name}`;
			fetch("https://never.example/", { signal: AbortSignal.abort() })
				.catch((error) => report(`before: ${describe(error)}`));
			const controller = new AbortController();
			fetch("https://slow.example/", { signal: controller.signal })
				.then(() => report("resolved"), (error) => report(`during: ${describe(error)}`));
			globalThis.__HOST_API_TRANSPORT__.subscribe(() => controller.abort());
			"#,
		),
	]);

	assert_eq!(host.take_reports(), ["before: AbortError"]);
	let requested: Vec<String> =
		host.requests.take().into_iter().map(|(_, request)| request.url).collect();
	assert_eq!(requested, ["https://slow.example/"]);

	guest.deliver_frame(Vec::new());
	guest.complete_request(1, Ok(response(200, "", "https://slow.example/")));

	assert_eq!(host.take_reports(), ["during: AbortError"]);
}

/// A script learns of a request it cannot make where it made it, as on the web: a header
/// that could start a second one, a body on a method that carries none, a redirect mode
/// the worker does not honour, and an address that is not absolute, since a worker has
/// no page to resolve it against.
#[test]
fn a_request_that_cannot_be_sent_is_refused_in_the_script() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const outcome = async (work) => {
				try {
					await work();
					return "accepted";
				} catch (error) {
					return error.name;
				}
			};
			const headers = new Headers([["Set-Cookie", "a=1"], ["set-cookie", "b=2"], ["X-B", "2"], ["x-a", "1"]]);
			headers.append("X-A", "again");
			const request = new Request("https://example.com/a", { method: "PUT", body: new Uint8Array([1, 2, 3]) });
			const copied = new Request(request, { headers: { "X-Extra": "1" } });
			report(JSON.stringify({
				splitHeader: await outcome(() => new Headers({ "X-A": "1\r\nX-B: 2" })),
				badName: await outcome(() => new Headers({ "bad name": "1" })),
				bodyOnGet: await outcome(() => fetch("https://example.com", { body: "x" })),
				relative: await outcome(() => fetch("/path")),
				manualRedirect: await outcome(() => fetch("https://example.com", { redirect: "manual" })),
				headers: [...headers],
				cookies: headers.getSetCookie(),
				copied: [copied.method, copied.url, [...copied.headers], [...new Uint8Array(await copied.arrayBuffer())]],
				original: [...(await request.bytes())],
				readTwice: await outcome(() => request.text()),
				status: await outcome(() => new Response("x", { status: 99 })),
				made: await Response.json({ a: 1 }, { status: 202 }).text(),
			}));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[concat!(
			r#"{"splitHeader":"TypeError","badName":"TypeError","bodyOnGet":"TypeError","relative":"TypeError","manualRedirect":"TypeError","#,
			r#""headers":[["set-cookie","a=1, b=2"],["x-a","1, again"],["x-b","2"]],"cookies":["a=1","b=2"],"#,
			r#""copied":["PUT","https://example.com/a",[["x-extra","1"]],[1,2,3]],"original":[1,2,3],"#,
			r#""readTwice":"TypeError","status":"RangeError","made":"{\"a\":1}"}"#
		)]
	);
	assert_eq!(host.requests.take(), []);
}

/// A handler that never returns must return control to the host once the host says to
/// stop. The script cannot catch that and carry on.
#[test]
fn the_host_ends_a_script_that_never_returns() {
	let reports = within_hang_guard(|| {
		let (host, guest) = start(&[
			REPORT,
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				globalThis.__HOST_API_TRANSPORT__.subscribe(() => {
					report("running");
					try {
						for (;;) {}
					} catch {
						report("caught the stop");
					}
					report("carried on");
				});
				"#,
			),
		]);
		host.interrupt_after_polls.set(Some(3));
		guest.deliver_frame(vec![0]);
		host.take_reports()
	});

	assert_eq!(reports, ["running"]);
}

/// A script can keep a turn running without one long call, by having each promise job
/// queue the next. The host's stop must end that as well.
#[test]
fn the_host_ends_a_chain_of_promise_jobs() {
	let jobs_run = within_hang_guard(|| {
		let (host, guest) = start(&[
			REPORT,
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				const again = () => {
					report("job");
					Promise.resolve().then(again);
				};
				globalThis.__HOST_API_TRANSPORT__.subscribe(again);
				"#,
			),
		]);
		host.interrupt_after_polls.set(Some(3));
		guest.deliver_frame(vec![0]);
		host.take_reports().len()
	});

	assert!(jobs_run >= 1, "the chain must have been running when the host stopped it");
}

/// A card shows a time as the phone does, "16:00" or "4:00 PM", and asks
/// `Intl.DateTimeFormat` which of the two that is. The answer is the device's setting,
/// unless the script asks for a cycle itself.
#[test]
fn a_script_learns_the_devices_hour_cycle_and_time_zone() {
	const WORKER: (&str, &str) = (
		"worker.js",
		r#"
		import { report } from "./report.js";
		const asked = (options) => new Intl.DateTimeFormat(undefined, options).resolvedOptions();
		report(JSON.stringify({
			device: asked({ hour: "numeric" }),
			forced: asked({ hour: "numeric", hour12: true }).hourCycle,
			withoutNew: Intl.DateTimeFormat().resolvedOptions(),
		}));
		"#,
	);
	let reports = [false, true].map(|hour12| {
		let host = Rc::new(MemoryHost {
			modules: [REPORT, WORKER].into_iter().collect(),
			..MemoryHost::default()
		});
		let _guest = Guest::start(host.clone(), &limits(), &device_time(hour12), "worker.js")
			.expect("the worker starts");
		host.take_reports()
	});

	let common = r#""locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"Europe/Berlin""#;
	let dates = r#""year":"numeric","month":"numeric","day":"numeric""#;
	assert_eq!(
		reports,
		[
			[format!(
				r#"{{"device":{{{common},"hourCycle":"h23","hour12":false,"hour":"numeric"}},"forced":"h12","withoutNew":{{{common},{dates}}}}}"#
			)],
			[format!(
				r#"{{"device":{{{common},"hourCycle":"h12","hour12":true,"hour":"numeric"}},"forced":"h12","withoutNew":{{{common},{dates}}}}}"#
			)],
		]
	);
}

/// What a formatter writes is what a user reads on a card. These are the strings a
/// browser writes for the same options in `en-US`, so a card looks the same in a worker,
/// but for the space before `AM` and `PM`, which a browser writes as a narrow one. The
/// `Date` methods must follow the device's hour cycle too, since a card may use those.
#[test]
fn a_date_is_formatted_as_a_browser_formats_it_in_english() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const afternoon = new Date(Date.UTC(2026, 6, 5, 16, 7, 9));
			const morning = new Date(Date.UTC(2026, 0, 21, 9, 0, 0));
			const format = (options, date = afternoon) =>
				new Intl.DateTimeFormat("en-US", { timeZone: "UTC", ...options }).format(date);
			const { format: detached } = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", hour: "numeric" });
			report(JSON.stringify([
				format({}),
				format({ dateStyle: "full", timeStyle: "short" }),
				format({ dateStyle: "medium" }),
				format({ dateStyle: "short", hour12: true, timeStyle: "medium" }),
				format({ month: "long", year: "numeric" }),
				format({ weekday: "short", day: "numeric", month: "short" }),
				format({ hour: "numeric", minute: "2-digit", hour12: true }),
				format({ hour: "numeric", minute: "2-digit", hour12: true }, morning),
				format({ hour: "numeric", minute: "2-digit" }, morning),
				format({ hour: "numeric", hour12: true }, new Date(Date.UTC(2026, 0, 1, 0))),
				format({ hour: "numeric", hourCycle: "h11" }, new Date(Date.UTC(2026, 0, 1, 0))),
				format({ hour: "numeric", hourCycle: "h24" }, new Date(Date.UTC(2026, 0, 1, 0))),
				format({ weekday: "short", hour: "numeric", hour12: true }),
				format({ weekday: "short", day: "numeric" }),
				format({ minute: "2-digit" }),
				format({ minute: "numeric", second: "numeric" }),
				format({ timeStyle: "long", hour12: true }),
				format({ hour: "numeric", timeZoneName: "long" }),
				afternoon.toLocaleTimeString("en-US", { timeZone: "UTC" }),
				afternoon.toLocaleDateString("en-US", { timeZone: "UTC", month: "long" }),
				afternoon.toLocaleString("en-US", { timeZone: "UTC", hour12: true }),
				detached(afternoon),
				new Intl.DateTimeFormat("en-US", { timeZone: "UTC", hour: "numeric", minute: "2-digit", hour12: true })
					.formatToParts(afternoon),
			]));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[concat!(
			r#"["7/5/2026","Sunday, July 5, 2026 at 16:07","Jul 5, 2026","7/5/26, 4:07:09 PM","July 2026","#,
			r#""Sun, Jul 5","4:07 PM","9:00 AM","09:00","12 AM","0 AM","24","Sun 4 PM","5 Sun","7","07:09","#,
			r#""4:07:09 PM UTC","16 Coordinated Universal Time","16:07:09","July","7/5/2026, 4:07:09 PM","16","#,
			r#"[{"type":"hour","value":"4"},{"type":"literal","value":":"},{"type":"minute","value":"07"},"#,
			r#"{"type":"literal","value":" "},{"type":"dayPeriod","value":"PM"}]]"#
		)]
	);
}

/// A worker has the device's time zone and UTC, and no data for any other. A library that
/// asks for another zone must get the error the standard names for an unknown one, which
/// it handles, and never a time in the wrong zone. The same goes for an option the
/// worker cannot follow. The other parts of `Intl` stay undefined, so a library that
/// looks for one before use takes the path it has for an engine without it.
#[test]
fn a_formatter_has_the_devices_time_zone_and_utc_and_refuses_any_other() {
	let (host, _guest) = start(&[
		REPORT,
		(
			"worker.js",
			r#"
			import { report } from "./report.js";
			const outcome = (run) => { try { return run(); } catch (error) { return error.name; } };
			const local = new Intl.DateTimeFormat("en-US", { timeZone: "europe/berlin" });
			report(JSON.stringify({
				device: local.resolvedOptions().timeZone,
				utc: new Intl.DateTimeFormat("en-US", { timeZone: "Etc/UTC" }).resolvedOptions().timeZone,
				other: outcome(() => new Intl.DateTimeFormat("en-US", { timeZone: "Asia/Tokyo" })),
				unknownWidth: outcome(() => new Intl.DateTimeFormat("en-US", { month: "wide" })),
				era: outcome(() => new Intl.DateTimeFormat("en-US", { era: "short" })),
				calendar: outcome(() => new Intl.DateTimeFormat("en-US", { calendar: "buddhist" })),
				text: outcome(() => new Intl.DateTimeFormat().format("2026-07-05")),
				constructor: new Intl.DateTimeFormat().constructor === Intl.DateTimeFormat,
				invalidDate: outcome(() => new Intl.DateTimeFormat().format(new Date(NaN))),
				otherParts: [typeof Intl.NumberFormat, typeof Intl.Collator],
				supported: Intl.DateTimeFormat.supportedLocalesOf(["en-GB", "de", "en"]),
			}));
			"#,
		),
	]);

	assert_eq!(
		host.take_reports(),
		[concat!(
			r#"{"device":"Europe/Berlin","utc":"UTC","other":"RangeError","unknownWidth":"RangeError","#,
			r#""era":"RangeError","calendar":"RangeError","text":"RangeError","constructor":true,"#,
			r#""invalidDate":"RangeError","#,
			r#""otherParts":["undefined","undefined"],"supported":["en-GB","en"]}"#
		)]
	);
}
