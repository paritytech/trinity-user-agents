//! A host's own chain config with the stack's chains written into it.

use std::path::Path;

use serde_json::{Map, Value, json};
use truapi::latest::ChainIdentifier;

use super::{
	StackServices, host_chain::HostChain, payment_asset::PaymentAssetFacts,
	payment_asset_reads::PaymentAssetChains,
};
use crate::store::{Db, core_db_config};

/// Why a host's chain config could not take the stack's chains.
#[must_use]
#[derive(Debug, derive_more::Display, derive_more::Error, uniffi::Error)]
pub enum ChainConfigError {
	/// The config is not a JSON array of chain objects that each carry a
	/// string `chainId`.
	#[display("chain config is not a list of chains: {reason}")]
	Malformed {
		/// What does not parse.
		reason: String,
	},
}

#[uniffi::export]
impl StackServices {
	/// `config`, the host's own chain config, with the stack's chains taken
	/// from the stack, and its payment asset from the stack's chains.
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
	/// The entries of the chain that issues the payment asset and of the
	/// chain that runs Coinage take the asset as [`PaymentAsset::write_into`]
	/// describes, from the facts the core read from those chains and keeps
	/// in the core database in `database_directory`. The asset stays as
	/// `config` lists it while the core keeps no facts, as before its first
	/// read or after a chain said it does not hold the asset, and when the
	/// database does not open, which is logged. Once what the core keeps
	/// changes, [`NativeStackCallbacks::chain_config_changed`] asks the host
	/// to take the config again.
	///
	/// Blocks the calling thread while it opens the database, which creates
	/// it and applies pending migrations, and reads the facts. Fails with
	/// [`ChainConfigError::Malformed`] when `config` is not a JSON array of
	/// objects that each carry a string `chainId`.
	///
	/// [`PaymentAsset::write_into`]: super::PaymentAsset::write_into
	/// [`NativeStackCallbacks::chain_config_changed`]: crate::native::NativeStackCallbacks::chain_config_changed
	pub fn chain_config(
		&self,
		config: &str,
		database_directory: String,
	) -> Result<String, ChainConfigError> {
		let facts = self.stored_payment_asset_facts(Path::new(&database_directory));
		self.write_chain_config(config, facts.as_ref())
	}
}

impl StackServices {
	/// `config` with the stack's chains written into it, and the payment
	/// asset when `facts` gives what its chains say of it.
	fn write_chain_config(
		&self,
		config: &str,
		facts: Option<&PaymentAssetFacts>,
	) -> Result<String, ChainConfigError> {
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
		if let (Some(asset), Some(facts)) = (&self.payment_asset, facts) {
			asset.write_into(&mut taken, facts);
		}
		Ok(serde_json::to_string(&taken).expect("JSON values always serialise"))
	}

	/// The payment asset's facts the core database in `directory` keeps for
	/// these services' chains. `None` when it keeps none, and when the
	/// database does not open or read, which is logged.
	fn stored_payment_asset_facts(&self, directory: &Path) -> Option<PaymentAssetFacts> {
		let chains = PaymentAssetChains::of(self)?;
		let stored = futures::executor::block_on(async {
			let db = Db::open(core_db_config(directory)).await?;
			chains.stored_facts(&db).await
		});
		stored
			.inspect_err(|error| {
				tracing::warn!("writing the payment asset as the chain config lists it: {error}");
			})
			.ok()
			.flatten()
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
