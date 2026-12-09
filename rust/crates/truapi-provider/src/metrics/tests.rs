use super::{ChainMetrics, Metric, MetricEntry, MetricKind, from_response};

/// smoldot's metric names and labels are unstable, so they must reach the
/// host as smoldot wrote them, with the counter and gauge kinds kept apart.
#[test]
fn a_response_carries_every_metric_as_smoldot_names_it() {
	let frame = r#"{"jsonrpc":"2.0","id":"truapi-provider:metrics","result":{"metrics":[
		{"name":"syncFinalizedBlockHeight","type":"gauge","entries":[{"value":12}]},
		{"name":"networkRequestsTotal","type":"counter","entries":[
			{"labels":{"protocol":"blocks","outcome":"success"},"value":3}
		]}
	]}}"#;

	assert_eq!(
		from_response(frame),
		Some(ChainMetrics {
			metrics: vec![
				Metric {
					name: "syncFinalizedBlockHeight".to_owned(),
					kind: MetricKind::Gauge,
					entries: vec![MetricEntry { labels: [].into(), value: 12.0 }],
				},
				Metric {
					name: "networkRequestsTotal".to_owned(),
					kind: MetricKind::Counter,
					entries: vec![MetricEntry {
						labels: [
							("protocol".to_owned(), "blocks".to_owned()),
							("outcome".to_owned(), "success".to_owned()),
						]
						.into(),
						value: 3.0,
					}],
				},
			],
		})
	);
}

/// An error answer has no reading in it, and the watch has to end on it
/// rather than report an empty one.
#[test]
fn an_error_answer_is_no_reading() {
	let frame = r#"{"jsonrpc":"2.0","id":"truapi-provider:metrics","error":{"code":-32601,"message":"Method not found"}}"#;
	assert_eq!(from_response(frame), None);
}
