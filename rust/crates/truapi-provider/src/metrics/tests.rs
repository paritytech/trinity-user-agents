use super::{ChainMetrics, Metric, MetricEntry, MetricKind, answer, request};
use crate::ProviderError;

/// smoldot's metric names and labels are unstable, so they must reach the
/// host as smoldot wrote them, with the counter and gauge kinds kept apart.
#[test]
fn a_response_carries_every_metric_as_smoldot_names_it() {
	let frame = r#"{"jsonrpc":"2.0","id":7,"result":{"metrics":[
		{"name":"syncFinalizedBlockHeight","type":"gauge","entries":[{"value":12}]},
		{"name":"networkRequestsTotal","type":"counter","entries":[
			{"labels":{"protocol":"blocks","outcome":"success"},"value":3}
		]}
	]}}"#;

	assert_eq!(
		answer(frame, 7),
		Some(Ok(ChainMetrics {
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
		}))
	);
}

/// An error answer has no reading in it, and the read has to fail on it
/// rather than report an empty one.
#[test]
fn an_error_answer_is_no_reading() {
	let frame = r#"{"jsonrpc":"2.0","id":7,"error":{"code":-32601,"message":"Method not found"}}"#;
	assert_eq!(
		answer(frame, 7),
		Some(Err(ProviderError::UnreadableMetrics { answer: frame.to_owned() }))
	);
}

/// A read dropped while it waited leaves its answer queued, and the next read
/// must not take that older reading, or an error in it, for its own.
#[test]
fn an_answer_to_another_request_is_skipped() {
	let reading = r#"{"jsonrpc":"2.0","id":6,"result":{"metrics":[]}}"#;
	let error = r#"{"jsonrpc":"2.0","id":6,"error":{"code":-32601,"message":"Method not found"}}"#;
	assert_eq!(answer(reading, 7), None);
	assert_eq!(answer(error, 7), None);
}

/// The id a read looks for in the answers is the one its request carries.
#[test]
fn a_request_carries_its_id() {
	let request: serde_json::Value = serde_json::from_str(&request(7)).expect("valid JSON");
	assert_eq!(
		request,
		serde_json::json!({ "jsonrpc": "2.0", "id": 7, "method": "sudo_unstable_metrics", "params": [] })
	);
}
