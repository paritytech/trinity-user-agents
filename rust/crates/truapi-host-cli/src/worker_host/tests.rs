use super::*;

// A worker holds the runtime it serves while it runs, so one left running
// after `/session` replaced that runtime would keep the old core, its `bun`
// process and its socket alive.
#[tokio::test]
async fn shutting_down_kills_every_live_worker_and_starts_none() {
	let provider: ProductId = "ramp.dot".parse().expect("valid product");
	let host = CliWorkerHost::new(
		Weak::new(),
		HashMap::from([(provider.clone(), WorkerSource::Script(PathBuf::from("worker.js")))]),
		None,
		Arc::new(Transcript::new(None, "funding")),
	);
	// A live worker, holding what it serves as `run` holds the runtime.
	let served = Arc::new(());
	let held = served.clone();
	let task = tokio::spawn(async move {
		let _held = held;
		std::future::pending::<()>().await;
	});
	host.running().live.insert(provider.clone(), (0, task.abort_handle()));

	host.shut_down();
	let killed = task.await.expect_err("the worker was killed").is_cancelled();
	host.start(&provider);

	assert_eq!((killed, Arc::strong_count(&served), host.running().live.len()), (true, 1, 0));
}
