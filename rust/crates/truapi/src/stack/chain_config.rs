//! A host's own chain config with the stack's chains written into it.

use serde_json::{Map, Value, json};
use truapi::latest::ChainIdentifier;

use super::{StackServices, host_chain::HostChain};

/// Why a host's chain config could not take the stack's chains.
#[must_use]
#[derive(Debug, derive_more::Display, derive_more::Error)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Error))]
pub enum ChainConfigError {
	/// The config is not a JSON array of chain objects that each carry a
	/// string `chainId`.
	#[display("chain config is not a list of chains: {reason}")]
	Malformed {
		/// What does not parse.
		reason: String,
	},
}

#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
impl StackServices {
	/// `config`, the host's own chain config, with the stack's chains taken
	/// from the stack.
	///
	/// `config` is a JSON array of chains as the apps' `chains_v2` config
	/// writes them. An entry under one of [`Self::chains`]' ids keeps what
	/// describes the app, such as its name, icon, assets and options, and
	/// takes the rest from the stack: its genesis hash, its nodes and the
	/// relay as its parent. Only the Bulletin chain's entry keeps
	/// `externalApi.hop`, set to the stack's HOP nodes, and only when the
	/// stack names some. An entry that names one of these chains by genesis
	/// hash under another id is left out when the config also lists the
	/// chain under its own id, since the app would otherwise list it twice.
	/// Every other entry, such as a chain outside the stack, stays as it is,
	/// and the entries keep their order.
	///
	/// A stack chain the config does not list under its own id is logged, and
	/// the core still runs it. The host's own features reach it only through
	/// an entry that names it by genesis hash, which then stays as the config
	/// has it. A build that runs a stack without the ids Parity's apps keep
	/// reaches its chains this way.
	///
	/// Fails with [`ChainConfigError::Malformed`] when `config` is not a JSON
	/// array of objects that each carry a string `chainId`.
	pub fn chain_config(&self, config: &str) -> Result<String, ChainConfigError> {
		let malformed = |reason: String| ChainConfigError::Malformed { reason };
		let entries: Vec<Map<String, Value>> =
			serde_json::from_str(config).map_err(|error| malformed(error.to_string()))?;
		let listed: Vec<&HostChain> = self
			.chains
			.iter()
			.filter(|chain| {
				let chain_id = Some(chain.chain_id.as_str());
				entries
					.iter()
					.any(|entry| entry.get("chainId").and_then(Value::as_str) == chain_id)
			})
			.collect();
		let mut taken = Vec::with_capacity(entries.len());
		for mut entry in entries {
			let chain_id = entry
				.get("chainId")
				.and_then(Value::as_str)
				.ok_or_else(|| malformed("an entry has no string chainId".to_owned()))?;
			match self.chains.iter().find(|chain| chain.chain_id == chain_id) {
				Some(chain) => {
					self.write_stack_fields(chain, &mut entry);
					taken.push(entry);
				},
				None if describes_one_of(&listed, chain_id, &entry) => {},
				None => taken.push(entry),
			}
		}
		for chain in self.chains.iter().filter(|chain| !listed.contains(chain)) {
			tracing::warn!(
				"the host's chain config has no entry {} for the stack's {} chain",
				chain.chain_id,
				chain.role,
			);
		}
		Ok(serde_json::to_string(&taken).expect("JSON values always serialise"))
	}
}

/// Whether the entry under `chain_id`, which is none of the stack's ids, has
/// the genesis hash of one of `chains`. A config writes the genesis hash as
/// `genesisHash`, or as the `chainId` of an entry without one.
fn describes_one_of(chains: &[&HostChain], chain_id: &str, entry: &Map<String, Value>) -> bool {
	let genesis_hash = entry.get("genesisHash").and_then(Value::as_str).unwrap_or(chain_id);
	let genesis_hash = genesis_hash.strip_prefix("0x").unwrap_or(genesis_hash);
	chains
		.iter()
		.any(|chain| hex::encode(chain.genesis_hash).eq_ignore_ascii_case(genesis_hash))
}

impl StackServices {
	/// Writes into `entry` what the stack says of `chain`.
	fn write_stack_fields(&self, chain: &HostChain, entry: &mut Map<String, Value>) {
		entry.insert("genesisHash".to_owned(), hex::encode(chain.genesis_hash).into());
		let nodes: Vec<Value> =
			chain.rpc.iter().map(|url| json!({ "url": url, "name": url })).collect();
		entry.insert("nodes".to_owned(), nodes.into());
		let relay: &str = ChainIdentifier::Relay.into();
		let parent = self.chains.iter().find(|candidate| candidate.role == relay);
		if let Some(parent) = parent &&
			chain.role != relay
		{
			entry.insert("parentId".to_owned(), parent.chain_id.clone().into());
		} else {
			entry.remove("parentId");
		}
		let bulletin: &str = ChainIdentifier::Bulletin.into();
		let hop_nodes = (chain.role == bulletin && !self.hop_nodes.is_empty())
			.then(|| Value::from(self.hop_nodes.clone()));
		let external_apis = entry.get_mut("externalApi").and_then(Value::as_object_mut);
		match (external_apis, hop_nodes) {
			(Some(external_apis), Some(hop_nodes)) => {
				external_apis.insert("hop".to_owned(), hop_nodes);
			},
			(Some(external_apis), None) => {
				external_apis.remove("hop");
			},
			(None, Some(hop_nodes)) => {
				entry.insert("externalApi".to_owned(), json!({ "hop": hop_nodes }));
			},
			(None, None) => {},
		}
	}
}

#[cfg(test)]
mod tests;
