use super::*;

// The worker is told a top-up started only once the ledger holds it, as a
// start this host forgets would read as unknown after a restart and never
// settle.
#[test]
fn a_start_the_ledger_cannot_keep_is_refused() {
	let directory = tempfile::tempdir().expect("temporary directory");
	let host = CliPaymentHost { ledger: directory.path().join("missing").join("ledger.jsonl") };
	let product = ProductContext::new_with_execution(
		"ramp.dot".parse().expect("valid product"),
		truapi::platform::ExecutableKind::Worker,
	);

	let started = futures::executor::block_on(host.top_up(
		&product,
		HostPaymentTopUpRequest {
			into: None,
			amount: 1,
			source: truapi::latest::PaymentTopUpSource::ProductAccount {
				derivation_index: truapi::latest::DerivationIndex::Index(0),
			},
			id: [1; 32],
			funding: None,
		},
	));

	assert!(matches!(started, Err(HostPaymentTopUpError::Unknown { .. })), "{started:?}");
}

// A session no provider serves, such as an `Out` ask when every provider
// serves only `In`, is dismissed once dotNS has answered for each provider
// rather than after the whole wait.
#[tokio::test(start_paused = true)]
async fn a_route_no_provider_serves_ends_once_every_provider_is_read() {
	let (_options, changed) = watch::channel(0);
	let waited = |read_after: Duration| {
		let changed = changed.clone();
		async move {
			let started = tokio::time::Instant::now();
			let selected =
				wait_for_route(|| None, || started.elapsed() >= read_after, changed).await;
			(selected, started.elapsed())
		}
	};

	let (read, read_after) = waited(Duration::from_secs(1)).await;
	let (unread, unread_after) = waited(Duration::MAX).await;

	assert_eq!((read, unread, unread_after), (None, None, PROVIDER_READ_WAIT));
	assert!(read_after <= Duration::from_secs(1) + PROVIDER_READ_POLL, "{read_after:?}");
}

#[test]
fn an_amount_reads_as_dollars_with_at_least_two_decimals() {
	assert_eq!(cash(10_000_000), "$10.00");
	assert_eq!(cash(10_500_000), "$10.50");
	assert_eq!(cash(1), "$0.000001");
	assert_eq!(cash(1_234_560), "$1.23456");
}
