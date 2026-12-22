//! Durable transaction recovery for the signing host.
//!
//! The durable engine hands a transaction back to the host when its
//! submission watch ends without a verdict, and reports that work is pending.
//! The app hosts answer by running `run_durable_recovery`, which settles every
//! live transaction from the chain. This module does the same for the CLI;
//! without it such a transaction keeps its last status for good.

use std::{fmt, future::Future, sync::Arc, time::Duration};

use tokio::sync::mpsc;
use tracing::warn;
use truapi::{HostRuntime, SigningHost, durable::DurableWorkObserver};

/// How much longer each retry after a failed recovery run waits than the one
/// before it.
const RETRY_STEP: Duration = Duration::from_secs(5);

/// The longest wait before a retry.
const RETRY_LIMIT: Duration = Duration::from_secs(60);

/// Passes the core's reports to the recovery task without blocking, since
/// they arrive on a core thread. While a run is queued, another report adds
/// nothing: the queued run covers it.
struct RecoveryReports(mpsc::Sender<()>);

impl DurableWorkObserver for RecoveryReports {
	fn durable_work_changed(&self, pending: bool) {
		if pending {
			let _ = self.0.try_send(());
		}
	}
}

/// Runs durable recovery for `runtime` whenever its core reports pending
/// work, one run at a time, until the runtime is dropped.
///
/// Call it before `start_core_services`: the report made at launch is the one
/// that settles work left from an earlier run.
pub fn install(runtime: &Arc<HostRuntime<SigningHost>>) {
	let (reports, received) = mpsc::channel(1);
	assert!(
		runtime.set_durable_work_observer(Arc::new(RecoveryReports(reports))),
		"a signing runtime installs its durable work observer once"
	);
	let runtime = Arc::downgrade(runtime);
	tokio::spawn(serve(received, move || {
		let runtime = runtime.upgrade()?;
		Some(async move { runtime.run_durable_recovery().await })
	}));
}

/// Runs `recover` once for each report until the reports end, or until
/// `recover` has nothing left to run.
///
/// The core does not report again for work that has not changed, so a run
/// that stops early is retried here, after a pause that grows by
/// [`RETRY_STEP`] up to [`RETRY_LIMIT`].
async fn serve<Run, Error>(
	mut reports: mpsc::Receiver<()>,
	mut recover: impl FnMut() -> Option<Run>,
) where
	Run: Future<Output = Result<(), Error>>,
	Error: fmt::Display,
{
	while reports.recv().await.is_some() {
		let mut failures = 0;
		loop {
			let Some(run) = recover() else {
				return;
			};
			let Err(error) = run.await else {
				break;
			};
			failures += 1;
			let pause = retry_pause(failures);
			warn!(%error, ?pause, "durable recovery stopped early; retrying");
			tokio::time::sleep(pause).await;
		}
	}
}

/// The wait before the retry that follows `failures` failed runs in a row.
fn retry_pause(failures: u32) -> Duration {
	RETRY_STEP.saturating_mul(failures).min(RETRY_LIMIT)
}

#[cfg(test)]
mod tests;
