//! Counters and gauges the embedded light client keeps for one chain, as
//! reported by smoldot's `sudo_unstable_metrics` and read through
//! [`EmbeddedChainProvider::read_metrics`](crate::EmbeddedChainProvider::read_metrics).
//!
//! smoldot marks the list of metrics and their labels unstable, so these types
//! carry each metric by the name smoldot gives it rather than as a field of
//! their own, and a metric smoldot adds or renames reaches the host unchanged.

use std::collections::HashMap;

use smoldot::json_rpc::{methods, parse};

use crate::ProviderError;

/// One reading of every metric smoldot reports for a chain.
///
/// The connection and discovery metrics (`networkConnections…`,
/// `networkDiscovery…`) count across every chain the client runs. The others
/// belong to this chain.
#[derive(Debug, PartialEq)]
#[cfg_attr(all(feature = "uniffi", not(target_arch = "wasm32")), derive(uniffi::Record))]
pub struct ChainMetrics {
	/// The metrics, in the order smoldot reports them.
	pub metrics: Vec<Metric>,
}

/// One named metric and its values.
#[derive(Debug, PartialEq)]
#[cfg_attr(all(feature = "uniffi", not(target_arch = "wasm32")), derive(uniffi::Record))]
pub struct Metric {
	/// smoldot's name for the metric, such as `syncFinalizedBlockHeight`. A
	/// metric whose name ends in `SecondsTotal` counts seconds.
	pub name: String,
	/// Whether the metric only grows or can go both ways.
	pub kind: MetricKind,
	/// One value per combination of labels. A metric without labels has a
	/// single entry whose `labels` are empty.
	pub entries: Vec<MetricEntry>,
}

/// How a metric's value moves.
#[derive(Debug, PartialEq)]
#[cfg_attr(all(feature = "uniffi", not(target_arch = "wasm32")), derive(uniffi::Enum))]
pub enum MetricKind {
	/// Only grows. A chain metric counts from when the chain last started, and a
	/// connection or discovery metric from when the client started.
	Counter,
	/// A current level, such as a block height or a number of peers.
	Gauge,
}

/// The value of a metric for one combination of labels.
#[derive(Debug, PartialEq)]
#[cfg_attr(all(feature = "uniffi", not(target_arch = "wasm32")), derive(uniffi::Record))]
pub struct MetricEntry {
	/// What this value is counted by, such as `protocol` and `outcome`.
	pub labels: HashMap<String, String>,
	/// The value.
	pub value: f64,
}

/// The `sudo_unstable_metrics` request with id `request_id`.
pub fn request(request_id: u64) -> String {
	format!(r#"{{"jsonrpc":"2.0","id":{request_id},"method":"sudo_unstable_metrics","params":[]}}"#)
}

/// What `frame` answers to the [`request`] with id `request_id`, or `None`
/// when it answers another request.
pub fn answer(frame: &str, request_id: u64) -> Option<Result<ChainMetrics, ProviderError>> {
	let unreadable = || ProviderError::UnreadableMetrics { answer: frame.to_owned() };
	let (id_json, result_json) = match parse::parse_response(frame) {
		Ok(parse::Response::Success { id_json, result_json }) => (id_json, Some(result_json)),
		Ok(parse::Response::Error { id_json, .. }) => (id_json, None),
		_ => return Some(Err(unreadable())),
	};
	if id_json != request_id.to_string() {
		return None;
	}
	let snapshot =
		result_json.and_then(|json| serde_json::from_str::<methods::MetricsSnapshot>(json).ok());
	Some(snapshot.map(reading).ok_or_else(unreadable))
}

fn reading(snapshot: methods::MetricsSnapshot) -> ChainMetrics {
	let metrics = snapshot
		.metrics
		.into_iter()
		.map(|metric| Metric {
			name: metric.name.into_owned(),
			kind: match metric.ty {
				methods::MetricType::Counter => MetricKind::Counter,
				methods::MetricType::Gauge => MetricKind::Gauge,
			},
			entries: metric
				.entries
				.into_iter()
				.map(|entry| MetricEntry {
					labels: entry
						.labels
						.into_iter()
						.map(|(key, value)| (key.into_owned(), value.into_owned()))
						.collect(),
					value: entry.value,
				})
				.collect(),
		})
		.collect();
	ChainMetrics { metrics }
}

#[cfg(test)]
mod tests;
