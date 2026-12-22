//! A recorded conversation with a product worker, replayed against [`ScriptWorker`].
//!
//! `fixtures/replay/worker/worker.js` is a worker bundled as a product ships one. It finds
//! the `@parity/truapi` client through `getClientSync()` and answers render requests with
//! the playground's Chat diagnosis tree. `fixtures/replay/corpus.bin` holds the frames a
//! host sent it and every frame it answered with, recorded in Polkadot Desktop's sandbox,
//! which already runs product workers. `scripts/worker-replay-fixtures.ts` writes both
//! and documents the corpus format.

use std::{fs, path::Path, sync::mpsc, time::Duration};

use truapi_worker::{
	EngineUsage, HttpRequest, LogLevel, RequestAnswer, TimeSettings, WorkerHost, WorkerLimits,
	WorkerScript, WorkerStop,
};

/// How long the test waits for a frame the worker should send. Only a hang runs into it.
const WAIT: Duration = Duration::from_secs(60);

struct Step {
	inbound: Vec<u8>,
	outbound: Vec<Vec<u8>>,
}

struct Corpus<'bytes> {
	rest: &'bytes [u8],
}

impl Corpus<'_> {
	fn take(&mut self, len: usize) -> Vec<u8> {
		let (taken, rest) = self.rest.split_at(len);
		self.rest = rest;
		taken.to_vec()
	}

	fn take_u32(&mut self) -> usize {
		let bytes: [u8; 4] = self.take(4).try_into().expect("four bytes");
		usize::try_from(u32::from_le_bytes(bytes)).expect("a length that fits")
	}

	fn take_frame(&mut self) -> Vec<u8> {
		let len = self.take_u32();
		self.take(len)
	}
}

fn recorded_steps() -> Vec<Step> {
	let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/replay/corpus.bin");
	let bytes = fs::read(path).expect("the recorded corpus");
	let mut corpus = Corpus { rest: &bytes };
	assert_eq!(corpus.take(4), b"QJSC", "the fixture must be a corpus");
	assert_eq!(corpus.take_u32(), 1, "the test reads version 1 of the corpus format");
	let steps: Vec<Step> = (0..corpus.take_u32())
		.map(|_| {
			let inbound = corpus.take_frame();
			let outbound = (0..corpus.take_u32()).map(|_| corpus.take_frame()).collect();
			Step { inbound, outbound }
		})
		.collect();
	assert!(corpus.rest.is_empty(), "the corpus must end with its last step");
	assert!(
		steps.iter().any(|step| !step.outbound.is_empty()),
		"a corpus without a recorded reply would check nothing"
	);
	steps
}

/// Where `replies` first departs from `recorded`, which has as many frames.
fn first_difference(replies: &[Vec<u8>], recorded: &[Vec<u8>]) -> Option<String> {
	let (frame, (reply, expected)) = replies
		.iter()
		.zip(recorded)
		.enumerate()
		.find(|(_, (reply, expected))| reply != expected)?;
	let same_bytes = reply.iter().zip(expected).take_while(|(sent, kept)| sent == kept).count();
	Some(format!(
		"reply {frame} is {} bytes where the recording has {}, and they differ from byte {same_bytes}",
		reply.len(),
		expected.len()
	))
}

struct ReplayHost {
	frames: mpsc::Sender<Vec<u8>>,
	stops: mpsc::Sender<WorkerStop>,
}

impl WorkerHost for ReplayHost {
	fn started(&self) {}

	fn send_frame(&self, frame: Vec<u8>) {
		let _ = self.frames.send(frame);
	}

	fn log(&self, level: LogLevel, message: &str) {
		eprintln!("worker {level:?}: {message}");
	}

	fn start_request(&self, _request: HttpRequest, _answer: RequestAnswer) {}

	fn used(&self, _usage: EngineUsage) {}

	fn stopped(&self, reason: WorkerStop) {
		let _ = self.stops.send(reason);
	}
}

/// The environment exists to run the client that products ship. Each reply must match,
/// byte for byte, what the same bundle answered in Polkadot Desktop's sandbox. No other
/// test fails when the environment lacks a global the client needs, or when a codec
/// writes one wrong byte.
#[test]
fn a_real_client_bundle_answers_a_recorded_conversation_byte_for_byte() {
	let steps = recorded_steps();
	let (frames, received) = mpsc::channel();
	let (stops, stopped) = mpsc::channel();
	let worker = crate::start_worker(
		WorkerScript {
			root: Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/replay/worker"),
			entry: "worker.js".to_string(),
			time: TimeSettings { time_zone: "UTC".to_string(), hour12: false },
		},
		WorkerLimits { heap_bytes: 32 << 20, turn_budget: WAIT, queued_frames: 1024 },
		ReplayHost { frames, stops },
	)
	.expect("start the worker thread");

	for (index, step) in steps.iter().enumerate() {
		worker.deliver(step.inbound.clone());
		let replies: Vec<Vec<u8>> = step
			.outbound
			.iter()
			.map(|_| {
				received.recv_timeout(WAIT).unwrap_or_else(|_| match stopped.try_recv() {
					Ok(reason) => panic!("step {index}: no reply, the worker ended: {reason:?}"),
					Err(_) => panic!("step {index}: no reply from a worker that is still running"),
				})
			})
			.collect();
		if let Some(difference) = first_difference(&replies, &step.outbound) {
			panic!("step {index}: {difference}");
		}
	}

	worker.stop();
	assert_eq!(stopped.recv_timeout(WAIT).expect("the worker ends"), WorkerStop::Stopped);
	let unrecorded = received.try_iter().count();
	assert_eq!(unrecorded, 0, "the worker sent frames the recording does not have");
}
