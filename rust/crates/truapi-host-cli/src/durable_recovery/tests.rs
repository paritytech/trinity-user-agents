use std::{
	future::{Ready, ready},
	sync::{
		Arc, Mutex,
		atomic::{AtomicUsize, Ordering},
	},
	time::Duration,
};

use tokio::{sync::Semaphore, time::Instant};

use super::*;

/// Lets every spawned task run until it waits again. Time is paused in these
/// tests, so the sleep ends as soon as nothing else can run.
async fn settle() {
	tokio::time::sleep(Duration::from_millis(1)).await;
}

/// Recovery must not run twice at once, and reports that arrive while it runs
/// must still be acted on: a run that started before a transaction was handed
/// back may finish without it. One queued run is enough for any number of them.
/// A report that nothing is pending starts nothing.
#[tokio::test(start_paused = true)]
async fn reports_during_a_run_queue_one_more_run() {
	let (reports, received) = mpsc::channel(1);
	let observer = RecoveryReports(reports);
	let runs = Arc::new(AtomicUsize::new(0));
	let finish = Arc::new(Semaphore::new(0));
	let task = tokio::spawn(serve(received, {
		let (runs, finish) = (runs.clone(), finish.clone());
		move || {
			let (runs, finish) = (runs.clone(), finish.clone());
			Some(async move {
				runs.fetch_add(1, Ordering::SeqCst);
				finish.acquire().await.expect("the semaphore stays open").forget();
				Ok::<(), String>(())
			})
		}
	}));

	observer.durable_work_changed(false);
	settle().await;
	let while_idle = runs.load(Ordering::SeqCst);
	observer.durable_work_changed(true);
	settle().await;
	observer.durable_work_changed(true);
	observer.durable_work_changed(true);
	settle().await;
	let during_first_run = runs.load(Ordering::SeqCst);
	finish.add_permits(2);
	settle().await;

	assert_eq!((while_idle, during_first_run, runs.load(Ordering::SeqCst)), (0, 1, 2));
	drop(observer);
	tokio::time::timeout(Duration::from_secs(1), task)
		.await
		.expect("the task ends once its reports do")
		.expect("the task does not panic");
}

/// The core reports work once, so a run that stops early, such as one that
/// lost a chain's heads, has to be retried here or the work waits for the
/// next restart. Retries back off so an outage is not hammered, and the
/// backoff starts over once a run settles, so a later outage is not met with
/// an old one's long pause.
#[tokio::test(start_paused = true)]
async fn a_run_that_stops_early_is_retried_until_it_settles() {
	let (reports, received) = mpsc::channel(1);
	let start = Instant::now();
	let run_times = Arc::new(Mutex::new(Vec::new()));
	let outcomes = [Err("heads lost"), Err("heads lost"), Ok(()), Err("heads lost"), Ok(())];
	reports.try_send(()).expect("the queue has room");
	let task = tokio::spawn(serve(received, {
		let run_times = run_times.clone();
		move || {
			let mut run_times = run_times.lock().expect("not poisoned");
			run_times.push(start.elapsed());
			Some(ready(outcomes[run_times.len() - 1]))
		}
	}));
	settle().await;
	reports.try_send(()).expect("the first report was taken");
	drop(reports);

	tokio::time::timeout(Duration::from_secs(60), task)
		.await
		.expect("the task ends once its reports do")
		.expect("the task does not panic");
	assert_eq!(
		*run_times.lock().expect("not poisoned"),
		[0, 5, 15, 15, 20].map(Duration::from_secs)
	);
}

#[test]
fn retry_pause_grows_to_its_limit() {
	assert_eq!(
		[1, 2, 12, 13, u32::MAX].map(retry_pause),
		[5, 10, 60, 60, 60].map(Duration::from_secs)
	);
}

/// The task holds the runtime weakly, so it must end once the runtime is gone
/// rather than wait for reports forever.
#[tokio::test(start_paused = true)]
async fn the_task_ends_once_the_runtime_is_gone() {
	let (reports, received) = mpsc::channel(1);
	reports.try_send(()).expect("the queue has room");

	let served = serve(received, || None::<Ready<Result<(), String>>>);

	tokio::time::timeout(Duration::from_secs(1), served)
		.await
		.expect("the task ends without a runtime");
}
