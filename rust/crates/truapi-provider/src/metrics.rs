//! Counters and gauges the embedded light client keeps for one chain, as
//! reported by smoldot's `sudo_unstable_metrics` and watched through
//! [`EmbeddedChainProvider::metrics`](crate::EmbeddedChainProvider::metrics).
//!
//! smoldot marks the list of metrics and their labels unstable, so these types
//! carry each metric by the name smoldot gives it rather than as a field of
//! their own, and a metric smoldot adds or renames reaches the host unchanged.

use std::collections::HashMap;

use smoldot::json_rpc::{methods, parse};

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

/// The metrics a `sudo_unstable_metrics` response frame carries, or `None`
/// for an error answer or a frame that is not one.
pub fn from_response(frame: &str) -> Option<ChainMetrics> {
	let parse::Response::Success { result_json, .. } = parse::parse_response(frame).ok()? else {
		return None;
	};
	let snapshot: methods::MetricsSnapshot = serde_json::from_str(result_json).ok()?;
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
	Some(ChainMetrics { metrics })
}

#[cfg(test)]
mod tests;
