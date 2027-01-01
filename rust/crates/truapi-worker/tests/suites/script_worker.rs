//! What a worker adds around its guest: modules read from a real folder, a thread of its
//! own, the turn budget and stopping. What a script finds in its environment is tested in
//! `truapi-worker-guest`.

use std::{
	fs, io,
	path::Path,
	process::Command,
	sync::mpsc,
	time::{Duration, Instant},
};

use tempfile::TempDir;
use truapi_worker::{
	EngineUsage, HttpFailure, HttpRequest, HttpResponse, LogLevel, RequestAnswer, ScriptWorker,
	StartError, TimeSettings, WorkerHost, WorkerLimits, WorkerScript, WorkerStop,
};

/// How long a test waits for a worker that should report. Only a hang runs into it.
const WAIT: Duration = Duration::from_secs(60);

struct RecordingHost {
	starts: mpsc::Sender<()>,
	frames: mpsc::Sender<Vec<u8>>,
	logs: mpsc::Sender<(LogLevel, String)>,
	requests: mpsc::Sender<(HttpRequest, RequestAnswer)>,
	usages: mpsc::Sender<EngineUsage>,
	stops: mpsc::Sender<WorkerStop>,
}

impl WorkerHost for RecordingHost {
	fn started(&self) {
		let _ = self.starts.send(());
	}

	fn send_frame(&self, frame: Vec<u8>) {
		let _ = self.frames.send(frame);
	}

	fn log(&self, level: LogLevel, message: &str) {
		let _ = self.logs.send((level, message.to_string()));
	}

	fn start_request(&self, request: HttpRequest, answer: RequestAnswer) {
		let _ = self.requests.send((request, answer));
	}

	fn used(&self, usage: EngineUsage) {
		let _ = self.usages.send(usage);
	}

	fn stopped(&self, reason: WorkerStop) {
		let _ = self.stops.send(reason);
	}
}

pub struct Running {
	pub worker: ScriptWorker,
	starts: mpsc::Receiver<()>,
	frames: mpsc::Receiver<Vec<u8>>,
	logs: mpsc::Receiver<(LogLevel, String)>,
	requests: mpsc::Receiver<(HttpRequest, RequestAnswer)>,
	usages: mpsc::Receiver<EngineUsage>,
	stops: mpsc::Receiver<WorkerStop>,
	_folder: TempDir,
}

impl Running {
	fn next_frame(&self) -> Vec<u8> {
		self.frames.recv_timeout(WAIT).expect("a frame from the worker")
	}

	pub fn next_report(&self) -> String {
		String::from_utf8(self.next_frame()).expect("a UTF-8 report")
	}

	fn next_request(&self) -> (HttpRequest, RequestAnswer) {
		self.requests.recv_timeout(WAIT).expect("a request from the worker")
	}

	/// Stop the worker and return every usage reading it reported.
	pub fn into_usages(self) -> Vec<EngineUsage> {
		drop(self.worker);
		self.usages.iter().collect()
	}

	pub fn next_log(&self) -> (LogLevel, String) {
		self.logs.recv_timeout(WAIT).expect("a log line from the worker")
	}

	pub fn stop_reason(&self) -> WorkerStop {
		self.stops.recv_timeout(WAIT).expect("the worker ends")
	}
}

/// Limits no test here reaches unless it sets a tighter one to test it.
pub fn limits() -> WorkerLimits {
	WorkerLimits { heap_bytes: 32 << 20, turn_budget: WAIT, queued_frames: 1024 }
}

fn write(root: &Path, name: &str, source: &str) {
	let path = root.join(name);
	fs::create_dir_all(path.parent().expect("a parent")).expect("create directory");
	fs::write(path, source).expect("write module");
}

/// Start a worker whose folder holds `modules`, with `worker.js` as entry.
pub fn run(modules: &[(&str, &str)], limits: WorkerLimits) -> Running {
	let folder = tempfile::tempdir().expect("temporary directory");
	let root = folder.path().join("worker");
	fs::create_dir_all(&root).expect("worker folder");
	for (name, source) in modules {
		write(&root, name, source);
	}
	run_in(folder, &root, limits)
}

fn device_time() -> TimeSettings {
	TimeSettings { time_zone: "America/Los_Angeles".to_string(), hour12: true }
}

fn run_in(folder: TempDir, root: &Path, limits: WorkerLimits) -> Running {
	let (starts, starts_received) = mpsc::channel();
	let (frames, frames_received) = mpsc::channel();
	let (logs, logs_received) = mpsc::channel();
	let (requests, requests_received) = mpsc::channel();
	let (usages, usages_received) = mpsc::channel();
	let (stops, stops_received) = mpsc::channel();
	let worker = crate::start_worker(
		WorkerScript {
			root: root.to_path_buf(),
			entry: "worker.js".to_string(),
			time: device_time(),
		},
		limits,
		RecordingHost { starts, frames, logs, requests, usages, stops },
	)
	.expect("start the worker thread");
	Running {
		worker,
		starts: starts_received,
		frames: frames_received,
		logs: logs_received,
		requests: requests_received,
		usages: usages_received,
		stops: stops_received,
		_folder: folder,
	}
}

/// Send `text` as a frame of UTF-8 bytes, for checks reported from JavaScript.
pub const REPORT: &str = r#"
export const report = (text) => __HOST_API_TRANSPORT__.postMessage(new TextEncoder().encode(String(text)));
"#;

/// A product's worker is a folder of modules on disk, and its owner is on another thread.
#[test]
fn a_worker_runs_the_modules_in_its_folder_and_exchanges_frames_with_its_owner() {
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

/// A worker reads only its own folder. Escaping it would let product code read anything
/// the app can, and a symlink inside the folder must not lead outside it.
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
}

#[test]
fn a_missing_folder_is_reported_without_starting() {
	let folder = tempfile::tempdir().expect("temporary directory");
	let missing = folder.path().join("absent");

	let running = run_in(folder, &missing, limits());

	assert_eq!(running.stop_reason(), WorkerStop::FolderUnavailable(io::ErrorKind::NotFound));
}

/// The core counts a worker as started only once its entry module has run, and treats one
/// whose entry fails as a failed start. It learns which from this report.
#[test]
fn a_worker_reports_that_it_started_only_when_its_entry_ran() {
	let started = run(&[("worker.js", "globalThis.ready = true;")], limits());
	let failed = run(&[("worker.js", r#"throw new Error("no configuration");"#)], limits());

	started
		.starts
		.recv_timeout(WAIT)
		.expect("the worker whose entry ran reports it");
	std::assert_matches!(failed.stop_reason(), WorkerStop::StartFailed(_));
	// The worker's thread drops its host a moment after it reports the stop.
	assert_eq!(
		failed.starts.recv_timeout(WAIT),
		Err(mpsc::RecvTimeoutError::Disconnected),
		"a worker whose entry threw never started"
	);
}

/// An entry that awaits the core's answer at its top level has started, since the answer
/// reaches it as a frame. When it then throws, the rest of the module never runs, and the
/// core can only start the worker again if it learns that.
#[test]
fn an_entry_that_throws_after_awaiting_a_frame_ends_the_worker() {
	let running = run(
		&[(
			"worker.js",
			r#"
			const transport = globalThis.__HOST_API_TRANSPORT__;
			await new Promise((answered) => transport.subscribe(answered));
			throw new Error("bad stored state");
			"#,
		)],
		limits(),
	);
	running
		.starts
		.recv_timeout(WAIT)
		.expect("an entry waiting for a frame has started");

	running.worker.deliver(vec![1]);

	let reason = running.stop_reason();
	assert!(
		matches!(&reason, WorkerStop::EntryFailed(error) if error.contains("bad stored state")),
		"the worker must end with the entry's error, got {reason:?}"
	);
}

/// Frames wait outside the script's heap limit, so a script that stops handling them must
/// not let them accumulate without limit. The worker ends, and its owner learns why.
#[test]
fn a_script_that_falls_too_far_behind_its_frames_ends_the_worker() {
	let running = run(
		&[("worker.js", "globalThis.__HOST_API_TRANSPORT__.subscribe(() => { for (;;) {} });")],
		WorkerLimits { queued_frames: 2, ..limits() },
	);

	for _ in 0..4 {
		running.worker.deliver(vec![0]);
	}

	assert_eq!(running.stop_reason(), WorkerStop::QueueFull);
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
fn a_timer_too_far_away_to_represent_harms_nothing() {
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
}

/// Pending timers are kept outside the script's heap limit, so a script must not be able
/// to set them without limit. A timer past the limit could only be dropped, and a script
/// waiting on a dropped timer waits forever, so the worker ends there and its owner learns
/// why.
#[test]
fn a_timer_past_the_most_a_worker_may_have_ends_the_worker() {
	let running = run(
		&[("worker.js", "for (let i = 0; i < 10001; i++) setTimeout(() => {}, 1e9);")],
		limits(),
	);

	assert_eq!(running.stop_reason(), WorkerStop::TooManyTimers);
}

/// The limit is on timers pending at once. A worker that clears its timers, or repeats
/// one on an interval, never runs out of them.
#[test]
fn timers_a_script_cleared_or_repeats_do_not_count_against_the_most_it_may_have() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				const never = () => {};
				for (let round = 0; round < 3; round++) {
					const pending = [];
					for (let i = 0; i < 9999; i++) pending.push(setTimeout(never, 1e9));
					pending.forEach(clearTimeout);
				}
				for (let i = 0; i < 9999; i++) setTimeout(never, 1e9);
				let ticks = 0;
				const repeating = setInterval(() => {
					if (++ticks === 3) {
						clearInterval(repeating);
						report("the interval ticked at the limit");
					}
				}, 1);
				"#,
			),
		],
		limits(),
	);

	assert_eq!(running.next_report(), "the interval ticked at the limit");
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

fn answer(status: u16, body: &str) -> HttpResponse {
	HttpResponse {
		status,
		status_text: String::new(),
		headers: Vec::new(),
		body: body.as_bytes().to_vec(),
		url: "https://api.example/answered".to_string(),
	}
}

/// A request is answered from another thread, long after the turn that made it ended.
/// The outcome must come back to the script as a turn of its own, whichever engine runs it.
#[test]
fn a_request_is_answered_from_another_thread_in_a_later_turn() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				fetch("https://api.example/items", { method: "POST", headers: { "X-A": "1" }, body: "payload" })
					.then(async (answer) => report(`${answer.status} ${answer.url} ${await answer.text()}`));
				fetch("https://api.example/down").catch((error) => report(error.message));
				"#,
			),
		],
		limits(),
	);

	let (first, first_answer) = running.next_request();
	let (second, second_answer) = running.next_request();
	let headers = [("content-type", "text/plain;charset=UTF-8"), ("x-a", "1")];
	let sent = HttpRequest {
		method: "POST".to_string(),
		url: "https://api.example/items".to_string(),
		headers: headers.map(|(name, value)| (name.to_string(), value.to_string())).to_vec(),
		body: b"payload".to_vec(),
	};
	assert_eq!((first, second.url.as_str()), (sent, "https://api.example/down"));

	second_answer.complete(Err(HttpFailure("unreachable".to_string())));
	assert_eq!(running.next_report(), "fetch failed: unreachable");
	first_answer.complete(Ok(answer(200, "done")));
	assert_eq!(running.next_report(), "200 https://api.example/answered done");
}

/// An owner that loses a request, by a bug or because it shut down, must not leave the
/// script waiting for ever.
#[test]
fn a_request_its_owner_drops_fails_in_the_script() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				fetch("https://api.example/").catch((error) => report(error.message));
				"#,
			),
		],
		limits(),
	);

	drop(running.next_request());

	assert_eq!(running.next_report(), "fetch failed: the request was abandoned");
}

/// Outcomes are held outside the script's heap limit, so a script may have only so many
/// requests unanswered. Giving up on a request does not free its place, because its
/// owner is still working on it. The place is free once the owner answers.
#[test]
fn a_worker_may_have_only_so_many_requests_unanswered() {
	let running = run(
		&[
			("report.js", REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				const attempt = (name) => fetch(`https://api.example/${name}`)
					.then((answer) => report(`${name}: ${answer.status}`), (error) => report(`${name}: ${error.message}`));
				const controller = new AbortController();
				for (let index = 0; index < 16; index++) {
					fetch(`https://api.example/${index}`, { signal: controller.signal }).catch(() => {});
				}
				controller.abort();
				attempt("over");
				globalThis.__HOST_API_TRANSPORT__.subscribe(() => attempt("after"));
				"#,
			),
		],
		limits(),
	);

	assert_eq!(
		running.next_report(),
		"over: fetch failed: 16 requests are unanswered, the most a worker may have"
	);
	let (first, first_answer) = running.next_request();
	first_answer.complete(Ok(answer(200, "late")));
	running.worker.deliver(vec![0]);
	let reached: Vec<String> = (1..=16).map(|_| running.next_request().0.url).collect();
	drop(first);

	assert_eq!(reached.last().map(String::as_str), Some("https://api.example/after"));
}

/// A worker whose app is suspended in the middle of a turn, or whose host is slow to take
/// a call, has used none of that time. The budget must count only what the script ran.
#[test]
fn time_a_turn_spends_blocked_does_not_count_against_its_budget() {
	struct SlowLog {
		release: mpsc::Receiver<()>,
		outcome: mpsc::Sender<Option<WorkerStop>>,
	}
	impl WorkerHost for SlowLog {
		fn started(&self) {
			let _ = self.outcome.send(None);
		}

		fn send_frame(&self, _frame: Vec<u8>) {}

		fn log(&self, _level: LogLevel, _message: &str) {
			let _ = self.release.recv();
		}

		fn start_request(&self, _request: HttpRequest, _answer: RequestAnswer) {}

		fn used(&self, _usage: EngineUsage) {}

		fn stopped(&self, reason: WorkerStop) {
			let _ = self.outcome.send(Some(reason));
		}
	}
	let budget = Duration::from_millis(50);
	let folder = tempfile::tempdir().expect("temporary directory");
	// The loop after the log makes QuickJS check the budget again before the turn ends.
	write(folder.path(), "worker.js", "console.log('held'); for (let i = 0; i < 100000; i++) {}");
	let (release, held) = mpsc::channel();
	let (outcome, outcomes) = mpsc::channel();
	let _worker = crate::start_worker(
		WorkerScript {
			root: folder.path().to_path_buf(),
			entry: "worker.js".to_string(),
			time: device_time(),
		},
		WorkerLimits { turn_budget: budget, ..limits() },
		SlowLog { release: held, outcome },
	)
	.expect("start the worker thread");

	std::thread::sleep(budget * 4);
	release.send(()).expect("the worker waits in its log call");

	assert_eq!(outcomes.recv_timeout(WAIT), Ok(None), "the worker started and did not end");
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

/// A product chooses what it logs, and the host's log is read in terminals and shipped
/// in reports, so escape sequences and oversized lines must not reach it.
#[test]
fn a_log_line_reaches_the_host_without_control_characters_and_cut_to_size() {
	let running = run(
		&[("worker.js", r#"console.log("a\x1b[2Jb\tc\r"); console.log("é".repeat(40000));"#)],
		limits(),
	);

	let escaped = running.next_log();
	let oversized = running.next_log();

	assert_eq!(escaped, (LogLevel::Info, "a\u{fffd}[2Jb\tc\u{fffd}".to_string()));
	let logged = "é".repeat(40000);
	let kept = oversized.1.strip_suffix('…');
	assert!(
		kept.is_some_and(|kept| kept.len() < logged.len() && logged.starts_with(kept)),
		"an oversized line must arrive as its own beginning and a cut mark, got {} bytes",
		oversized.1.len()
	);
}

#[test]
fn stopping_an_idle_worker_reports_that_it_was_stopped() {
	let running = run(&[("worker.js", "")], limits());

	running.worker.stop();

	assert_eq!(running.stop_reason(), WorkerStop::Stopped);
}

/// The worker's owner stops it from a loop other workers wait on, so stopping returns at
/// once and still ends a script that would run for the rest of its budget.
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
		limits(),
	);
	running.worker.deliver(vec![0]);
	assert_eq!(running.next_report(), "busy");

	let asked = Instant::now();
	running.worker.stop();
	let returned_after = asked.elapsed();

	assert_eq!(running.stop_reason(), WorkerStop::Stopped);
	assert!(
		returned_after < WAIT / 2,
		"stop waited {returned_after:?} for a script that never returns"
	);
}

#[test]
fn dropping_the_handle_stops_the_worker() {
	let Running { worker, stops, _folder, .. } = run(&[("worker.js", "")], limits());

	drop(worker);

	assert_eq!(stops.recv_timeout(WAIT).expect("the worker ends"), WorkerStop::Stopped);
}

/// Set, to any value, for the second run of this test binary. The time zone of that run
/// is in `TZ`.
const SECOND_RUN: &str = "TRUAPI_WORKER_TEST_SECOND_RUN";

/// A script shows times to the user, so its `Date` must read the local time of the
/// device, daylight saving included, on whichever engine runs it. A process keeps one
/// time zone for its whole life, so the test runs this binary a second time in another.
#[test]
fn a_worker_reads_local_time_in_the_zone_of_its_process() {
	if std::env::var_os(SECOND_RUN).is_some() {
		let running = run(
			&[
				("report.js", REPORT),
				(
					"worker.js",
					r#"
					import { report } from "./report.js";
					const winter = new Date(Date.UTC(2026, 0, 15, 12));
					const summer = new Date(Date.UTC(2026, 6, 15, 12));
					const formatted = new Intl.DateTimeFormat("en-US", { hour: "numeric", timeZoneName: "short" }).format(summer);
					report([
						winter.getTimezoneOffset(), winter.getHours(), summer.getTimezoneOffset(),
						new Date(2026, 6, 15, 9).toISOString(), summer.toString(), formatted,
					].join(" | "));
					"#,
				),
			],
			limits(),
		);
		println!("local time: {}", running.next_report());
		return;
	}

	let this_binary = std::env::current_exe().expect("the path of this test binary");
	let second_run = Command::new(this_binary)
		.args(["a_worker_reads_local_time_in_the_zone_of_its_process", "--nocapture"])
		.env("TZ", "PST8PDT,M3.2.0,M11.1.0")
		.env(SECOND_RUN, "1")
		.output()
		.expect("run this test binary again");
	let printed = String::from_utf8_lossy(&second_run.stdout);
	let read = printed
		.lines()
		.find_map(|line| line.split_once("local time: "))
		.map(|(_, read)| read);

	assert_eq!(
		read,
		Some(
			"480 | 4 | 420 | 2026-07-15T16:00:00.000Z | Wed Jul 15 2026 05:00:00 GMT-0700 | 5 AM GMT-7"
		),
		"the second run ended with {} and wrote {}",
		second_run.status,
		String::from_utf8_lossy(&second_run.stderr)
	);
}
