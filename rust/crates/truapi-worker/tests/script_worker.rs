//! A worker runs real ES modules from a folder, as a product's worker does, and is
//! observed only through its host.

use std::{
	fs, io,
	path::Path,
	sync::mpsc,
	time::{Duration, Instant},
};

use truapi_worker::{
	LogLevel, ScriptWorker, StartError, WorkerHost, WorkerLimits, WorkerScript, WorkerStop,
};

const WAIT: Duration = Duration::from_secs(5);

struct RecordingHost {
	frames: mpsc::Sender<Vec<u8>>,
	logs: mpsc::Sender<(LogLevel, String)>,
	stops: mpsc::Sender<WorkerStop>,
}

impl WorkerHost for RecordingHost {
	fn send_frame(&self, frame: Vec<u8>) {
		let _ = self.frames.send(frame);
	}

	fn log(&self, level: LogLevel, message: &str) {
		let _ = self.logs.send((level, message.to_string()));
	}

	fn stopped(&self, reason: WorkerStop) {
		let _ = self.stops.send(reason);
	}
}

struct Running {
	worker: ScriptWorker,
	frames: mpsc::Receiver<Vec<u8>>,
	logs: mpsc::Receiver<(LogLevel, String)>,
	stops: mpsc::Receiver<WorkerStop>,
	_folder: tempfile::TempDir,
}

impl Running {
	fn next_frame(&self) -> Vec<u8> {
		self.frames.recv_timeout(WAIT).expect("a frame from the worker")
	}

	fn next_report(&self) -> String {
		String::from_utf8(self.next_frame()).expect("a UTF-8 report")
	}

	fn stop_reason(&self) -> WorkerStop {
		self.stops.recv_timeout(WAIT).expect("the worker ends")
	}
}

fn limits() -> WorkerLimits {
	WorkerLimits { heap_bytes: 32 << 20, turn_budget: Duration::from_secs(1) }
}

fn write(root: &Path, name: &str, source: &str) {
	let path = root.join(name);
	fs::create_dir_all(path.parent().expect("a parent")).expect("create directory");
	fs::write(path, source).expect("write module");
}

/// Start a worker whose folder holds `modules`, with `worker.js` as entry.
fn run(modules: &[(&str, &str)], limits: WorkerLimits) -> Running {
	let folder = tempfile::tempdir().expect("temporary directory");
	let root = folder.path().join("worker");
	fs::create_dir_all(&root).expect("worker folder");
	for (name, source) in modules {
		write(&root, name, source);
	}
	run_in(folder, &root, limits)
}

fn run_in(folder: tempfile::TempDir, root: &Path, limits: WorkerLimits) -> Running {
	let (frames, frames_received) = mpsc::channel();
	let (logs, logs_received) = mpsc::channel();
	let (stops, stops_received) = mpsc::channel();
	let worker = ScriptWorker::start(
		WorkerScript { root: root.to_path_buf(), entry: "worker.js".to_string() },
		limits,
		RecordingHost { frames, logs, stops },
	)
	.expect("start the worker thread");
	Running {
		worker,
		frames: frames_received,
		logs: logs_received,
		stops: stops_received,
		_folder: folder,
	}
}

/// Send `text` as a frame of UTF-8 bytes, for checks reported from JavaScript.
const REPORT: &str = r#"
export const report = (text) => __HOST_API_TRANSPORT__.postMessage(new TextEncoder().encode(String(text)));
"#;

/// `getClientSync()` in `@parity/truapi` talks to the core only through
/// `__HOST_API_TRANSPORT__`, so frames delivered by the host must reach its subscriber
/// and what it posts must reach the host, across module imports.
#[test]
fn frames_flow_through_the_host_transport_across_module_imports() {
	let running = run(
		&[
			(
				"lib/reverse.js",
				"export const reverse = (bytes) => Uint8Array.from(bytes).reverse();",
			),
			(
				"worker.js",
				r#"
				import { reverse } from "./lib/reverse.js";
				const transport = globalThis.__HOST_API_TRANSPORT__;
				transport.subscribe((frame) => transport.postMessage(reverse(frame)));
				"#,
			),
		],
		limits(),
	);

	running.worker.deliver(vec![1, 2, 3]);

	assert_eq!(running.next_frame(), vec![3, 2, 1]);
}

/// The client uses the transport only where there is no `window` and the transport has
/// every `HostTransport` method. Without one of them the product has no host.
#[test]
fn the_transport_has_the_shape_the_client_looks_for() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				const transport = globalThis.__HOST_API_TRANSPORT__;
				const statuses = [];
				transport.subscribeConnectionStatus((status) => statuses.push(status));
				report(JSON.stringify({
					window: typeof window,
					methods: ["postMessage", "subscribe", "subscribeReset", "prepare", "subscribeConnectionStatus"]
						.filter((name) => typeof transport[name] === "function"),
					prepared: transport.prepare({}) instanceof Promise,
					statuses,
				}));
				"#,
			),
		],
		limits(),
	);

	assert_eq!(
		running.next_report(),
		r#"{"window":"undefined","methods":["postMessage","subscribe","subscribeReset","prepare","subscribeConnectionStatus"],"prepared":true,"statuses":["connected"]}"#
	);
}

/// A worker reads only its own folder. Escaping it would let product code read anything
/// the app can.
#[test]
fn an_import_outside_the_folder_fails_the_start() {
	let running = run(&[("worker.js", r#"import "../secret.js";"#)], limits());

	let reason = running.stop_reason();
	assert!(
		matches!(&reason, WorkerStop::StartFailed(StartError::Entry(error)) if error.contains("../secret.js")),
		"the start must fail naming the refused import, got {reason:?}"
	);
}

/// A symlink inside the folder must not lead outside it either.
#[cfg(unix)]
#[test]
fn an_import_through_a_symlink_out_of_the_folder_fails_the_start() {
	let folder = tempfile::tempdir().expect("temporary directory");
	let root = folder.path().join("worker");
	fs::create_dir_all(&root).expect("worker folder");
	write(folder.path(), "secret.js", "export const secret = 1;");
	std::os::unix::fs::symlink(folder.path().join("secret.js"), root.join("link.js"))
		.expect("symlink");
	write(&root, "worker.js", r#"import "./link.js";"#);

	let running = run_in(folder, &root, limits());

	let reason = running.stop_reason();
	assert!(
		matches!(&reason, WorkerStop::StartFailed(StartError::Entry(error)) if error.contains("link.js")),
		"the start must fail naming the refused import, got {reason:?}"
	);
	assert_eq!(
		running.logs.recv_timeout(WAIT).expect("the refusal is logged"),
		(
			LogLevel::Error,
			"module link.js cannot be loaded: it resolves outside the worker's folder".to_string()
		)
	);
}

/// A bare specifier names nothing in a worker's folder, because a worker bundles its
/// dependencies.
#[test]
fn a_bare_import_fails_the_start() {
	let running = run(&[("worker.js", r#"import "react";"#)], limits());

	let reason = running.stop_reason();
	assert!(
		matches!(&reason, WorkerStop::StartFailed(StartError::Entry(error)) if error.contains("react")),
		"the start must fail naming the refused import, got {reason:?}"
	);
}

#[test]
fn a_missing_folder_is_reported_without_starting() {
	let folder = tempfile::tempdir().expect("temporary directory");
	let missing = folder.path().join("absent");

	let running = run_in(folder, &missing, limits());

	assert_eq!(running.stop_reason(), WorkerStop::FolderUnavailable(io::ErrorKind::NotFound));
}

#[test]
fn timers_fire_in_order_and_a_cleared_timer_never_fires() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				setTimeout(() => report("second"), 40);
				setTimeout(() => report("first"), 10);
				const cleared = setTimeout(() => report("cleared"), 20);
				clearTimeout(cleared);
				setTimeout(() => report("third"), 70);
				"#,
			),
		],
		limits(),
	);

	let order: Vec<String> = (0..3).map(|_| running.next_report()).collect();

	assert_eq!(order, ["first", "second", "third"]);
	assert!(
		running.frames.recv_timeout(Duration::from_millis(100)).is_err(),
		"the cleared timer must not report"
	);
}

/// A worker that keeps receiving frames still fires the timers its script set.
#[test]
fn a_due_timer_fires_between_queued_frames() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				setTimeout(() => report("timer"), 20);
				globalThis.__HOST_API_TRANSPORT__.subscribe((frame) => {
					const until = performance.now() + 2;
					while (performance.now() < until) {}
					if (frame[0] === 1) report("last frame");
				});
				"#,
			),
		],
		limits(),
	);
	for _ in 0..200 {
		running.worker.deliver(vec![0]);
	}
	running.worker.deliver(vec![1]);

	assert_eq!(running.next_report(), "timer");
}

/// A script chooses its own delays, so one the clock cannot represent must leave the
/// worker running instead of panicking its thread.
#[test]
fn a_timer_too_far_away_to_represent_never_fires_and_harms_nothing() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				setTimeout(() => report("never"), Infinity);
				setTimeout(() => report("never"), 1e300);
				setTimeout(() => report("soon"), 5);
				"#,
			),
		],
		limits(),
	);

	assert_eq!(running.next_report(), "soon");
	assert!(
		running.frames.recv_timeout(Duration::from_millis(100)).is_err(),
		"a timer that never comes due must not report"
	);
}

/// A handler that never returns must not keep the worker's thread. The turn budget ends
/// the worker, and its owner learns why.
#[test]
fn a_turn_past_the_budget_ends_the_worker() {
	let running = run(
		&[("worker.js", "globalThis.__HOST_API_TRANSPORT__.subscribe(() => { for (;;) {} });")],
		WorkerLimits { turn_budget: Duration::from_millis(100), ..limits() },
	);

	running.worker.deliver(vec![0]);

	assert_eq!(running.stop_reason(), WorkerStop::BudgetExceeded);
}

/// A script can keep a turn running without one long call, by having each promise job
/// queue the next. The budget covers the whole turn, so that ends the worker as well.
#[test]
fn a_chain_of_promise_jobs_past_the_budget_ends_the_worker() {
	let running = run(
		&[(
			"worker.js",
			r#"
			const spin = () => {
				Promise.resolve().then(spin);
				for (let i = 0; i < 200000; i++) {}
			};
			spin();
			"#,
		)],
		WorkerLimits { turn_budget: Duration::from_millis(100), ..limits() },
	);

	assert_eq!(running.stop_reason(), WorkerStop::BudgetExceeded);
}

/// An entry that never returns is over budget too, not a failed start.
#[test]
fn an_entry_past_the_budget_ends_the_worker() {
	let running = run(
		&[("worker.js", "for (;;) {}")],
		WorkerLimits { turn_budget: Duration::from_millis(100), ..limits() },
	);

	assert_eq!(running.stop_reason(), WorkerStop::BudgetExceeded);
}

/// The heap limit is a recoverable error for the script, not a crash of the app around it.
#[test]
fn the_heap_limit_throws_an_error_the_script_can_catch() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				const chunks = [];
				try {
					for (;;) chunks.push(new Uint8Array(1 << 20));
				} catch (error) {
					chunks.length = 0;
					report(String(error));
				}
				"#,
			),
		],
		WorkerLimits { heap_bytes: 8 << 20, ..limits() },
	);

	assert_eq!(running.next_report(), "InternalError: out of memory");
}

/// Bytes the environment gives the script count against the heap limit like any other
/// allocation. Otherwise a script could hold memory the limit does not count.
#[test]
fn encoded_text_counts_against_the_heap_limit() {
	let running = run(
		&[
			("report.js", REPORT),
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
					outcome = String(error);
				}
				report(outcome);
				"#,
			),
		],
		WorkerLimits { heap_bytes: 8 << 20, ..limits() },
	);

	assert_eq!(running.next_report(), "InternalError: out of memory");
}

/// Feature detection by `typeof` keeps working for the web APIs a worker does not get.
/// Using one throws an error that names it. The script cannot access the raw host
/// bindings.
#[test]
fn absent_web_apis_throw_a_named_error() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				const attempt = (use) => {
					try {
						use();
						return "allowed";
					} catch (error) {
						return `${error.name}: ${error.message}`;
					}
				};
				report(JSON.stringify({
					fetch: attempt(() => fetch("https://example.com")),
					localStorage: attempt(() => localStorage.getItem("key")),
					storageType: typeof localStorage,
					rawHost: typeof __host,
				}));
				"#,
			),
		],
		limits(),
	);

	assert_eq!(
		running.next_report(),
		r#"{"fetch":"ApiUnavailableError: fetch is not available in a product worker","localStorage":"ApiUnavailableError: localStorage is not available in a product worker","storageType":"object","rawHost":"undefined"}"#
	);
}

/// The host produces random bytes outside the script's heap limit, so one call must not
/// be able to ask for an unbounded amount.
#[test]
fn random_values_fill_the_array_up_to_the_web_quota() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				const filled = crypto.getRandomValues(new Uint8Array(64));
				let refused = "allowed";
				try {
					crypto.getRandomValues(new Uint8Array(65537));
				} catch (error) {
					refused = error.name;
				}
				report(JSON.stringify({ nonZero: filled.some((byte) => byte !== 0), refused }));
				"#,
			),
		],
		limits(),
	);

	assert_eq!(running.next_report(), r#"{"nonZero":true,"refused":"RangeError"}"#);
}

#[test]
fn console_lines_reach_the_host_with_their_level() {
	let running = run(&[("worker.js", r#"console.warn("low", { battery: 5 });"#)], limits());

	assert_eq!(
		running.logs.recv_timeout(WAIT).expect("a log line"),
		(LogLevel::Warn, r#"low {"battery":5}"#.to_string())
	);
}

/// A product chooses what it logs, and the host's log is read in terminals and shipped
/// in reports, so escape sequences and oversized lines must not reach it.
#[test]
fn a_log_line_reaches_the_host_without_control_characters_and_cut_to_size() {
	let running = run(
		&[("worker.js", r#"console.log("a\x1b[2Jb\tc\r"); console.log("é".repeat(40000));"#)],
		limits(),
	);

	let escaped = running.logs.recv_timeout(WAIT).expect("the first line");
	let oversized = running.logs.recv_timeout(WAIT).expect("the second line");

	assert_eq!(escaped, (LogLevel::Info, "a\u{fffd}[2Jb\tc\u{fffd}".to_string()));
	assert_eq!(oversized, (LogLevel::Info, format!("{}…", "é".repeat(32768))));
}

/// A frame is often a view into a larger buffer, as a codec's output is, and only the
/// bytes of the view belong to the frame.
#[test]
fn a_frame_posted_as_a_view_carries_only_the_bytes_of_the_view() {
	let running = run(
		&[(
			"worker.js",
			r#"
			const transport = globalThis.__HOST_API_TRANSPORT__;
			const buffer = Uint8Array.of(9, 1, 2, 3, 9).buffer;
			transport.postMessage(new Uint8Array(buffer, 1, 3));
			transport.postMessage(new DataView(buffer, 3, 2));
			transport.postMessage(buffer);
			"#,
		)],
		limits(),
	);

	let frames: Vec<Vec<u8>> = (0..3).map(|_| running.next_frame()).collect();

	assert_eq!(frames, [vec![1, 2, 3], vec![3, 9], vec![9, 1, 2, 3, 9]]);
}

#[test]
fn stopping_an_idle_worker_reports_that_it_was_stopped() {
	let running = run(&[("worker.js", "")], limits());

	running.worker.stop();

	assert_eq!(running.stop_reason(), WorkerStop::Stopped);
}

/// The worker's owner stops it from a loop other workers wait on, so stopping returns at
/// once and still cuts off a script that would run for the rest of its budget.
#[test]
fn stopping_cuts_off_a_running_script_without_waiting_for_it() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				globalThis.__HOST_API_TRANSPORT__.subscribe(() => {
					report("busy");
					for (;;) {}
				});
				"#,
			),
		],
		WorkerLimits { turn_budget: Duration::from_secs(60), ..limits() },
	);
	running.worker.deliver(vec![0]);
	assert_eq!(running.next_report(), "busy");

	let asked = Instant::now();
	running.worker.stop();
	let returned_after = asked.elapsed();

	assert_eq!(running.stop_reason(), WorkerStop::Stopped);
	assert!(
		returned_after < Duration::from_secs(1),
		"stop waited {returned_after:?} for a script that never returns"
	);
}

#[test]
fn dropping_the_handle_stops_the_worker() {
	let Running { worker, stops, _folder, .. } = run(&[("worker.js", "")], limits());

	drop(worker);

	assert_eq!(stops.recv_timeout(WAIT).expect("the worker ends"), WorkerStop::Stopped);
}
