//! A host's own chain config with the stack's chains written into it.

use std::{collections::BTreeMap, path::Path};

use parity_scale_codec::{Decode, Encode, Input};
use serde_json::{Map, Value, json};
use truapi::latest::ChainIdentifier;

use super::{
	StackServices,
	address_prefix::AddressPrefix,
	host_chain::HostChain,
	native_token::NativeToken,
	payment_asset_reads::{PaymentAssetChains, PaymentAssetFacts},
};
use crate::{
	host_logic::funding::DECIMALS_LIMIT,
	store::{Db, DbError, core_db_config},
};

/// The asset `asset_id` among the assets of `entry`, a chain's entry in the
/// apps' `chains_v2` format. `None` when the entry lists no such asset.
pub fn asset_mut(entry: &mut Map<String, Value>, asset_id: u32) -> Option<&mut Map<String, Value>> {
	let assets = entry.get_mut("assets")?.as_array_mut()?;
	let asset = assets
		.iter_mut()
		.find(|asset| asset.get("assetId").and_then(Value::as_u64) == Some(asset_id.into()))?;
	asset.as_object_mut()
}

/// Writes `token` as the `symbol` and `precision` of `asset`, an asset of a
/// chain's entry in the apps' `chains_v2` format.
pub fn write_token(asset: &mut Map<String, Value>, token: &Token) {
	asset.insert("symbol".to_owned(), token.symbol().into());
	asset.insert("precision".to_owned(), token.decimals().into());
}

/// The longest symbol, in bytes, a token in a chain config can have: the most
/// Asset Hub allows for an asset's symbol.
pub const MAX_SYMBOL_BYTES: usize = 50;

/// A token's symbol and the number of decimals of its amounts, as a chain
/// config shows them.
///
/// Its symbol is 1 to [`MAX_SYMBOL_BYTES`] bytes long and it has at most
/// [`DECIMALS_LIMIT`] decimals, whether it was read from a chain or decoded
/// from the core database.
#[derive(Encode, PartialEq)]
#[cfg_attr(test, derive(Clone, Debug))]
pub struct Token {
	symbol: String,
	decimals: u8,
}

impl Token {
	/// `symbol` with `decimals`, `None` outside the limits [`Token`] names.
	pub fn try_new(symbol: String, decimals: u8) -> Option<Self> {
		let fits = (1..=MAX_SYMBOL_BYTES).contains(&symbol.len()) && decimals <= DECIMALS_LIMIT;
		fits.then_some(Self { symbol, decimals })
	}

	/// The token's symbol.
	pub fn symbol(&self) -> &str {
		&self.symbol
	}

	/// The number of decimals of the token's amounts.
	pub fn decimals(&self) -> u8 {
		self.decimals
	}
}

impl Decode for Token {
	fn decode<I: Input>(input: &mut I) -> Result<Self, parity_scale_codec::Error> {
		let symbol = String::decode(input)?;
		let decimals = u8::decode(input)?;
		Self::try_new(symbol, decimals).ok_or_else(|| "the token is outside the limits".into())
	}
}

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
	/// `config`, the host's `chains_v2` JSON array, with the stack's chains,
	/// their native tokens and address prefixes, and the stack's payment
	/// asset written in.
	///
	/// Entries under [`Self::chains`]' ids take `genesisHash`, `nodes`,
	/// `externalApi.hop` and, when the relay has an entry under its id,
	/// `parentId` from the stack. They also take `nodeSelectionStrategy`
	/// `uniform`, so each app starts at a random one of a chain's endpoints
	/// and the apps on a stack spread over them. An entry under another id
	/// with the genesis hash of one of those entries is dropped, and any
	/// `parentId` naming it is changed to that entry's id. Other entries stay
	/// as they are.
	///
	/// No entry is added for a chain `config` does not list; the core logs a
	/// warning instead. An app's config lists no chain of a stack a person
	/// imported, whose ids come from its link, so the result has none of that
	/// stack's chains and no payment asset.
	///
	/// Each stack chain's entry takes the native token its spec names as the
	/// `symbol` and `precision` of its asset with `assetId` 0, and an entry
	/// without that asset gets none. Each takes as `addressPrefix` the address
	/// prefix the core read from its runtime. The payment asset goes into the
	/// entries of the chain that issues it and the chain that runs Coinage,
	/// under the ids [`Self::payment_asset`] gives, and an entry without it
	/// gets it. It takes `typeExtras` naming its id on the chain that issues it
	/// and its location on the chain that runs Coinage, and its name, icon and
	/// other fields stay as `config` has them. The token's symbol and decimals,
	/// the address prefix, and the asset's symbol, decimals and sufficiency are
	/// what the core read from the chains and stored in the core database in
	/// `database_directory`. While the core has nothing stored for one of them,
	/// or the database does not open, it stays as `config` lists it.
	/// [`NativeStackCallbacks::chain_config_changed`] tells the host when the
	/// result may have changed.
	///
	/// Blocks while it opens and reads the core database. Fails with
	/// [`ChainConfigError::Malformed`] when `config` does not parse.
	///
	/// [`NativeStackCallbacks::chain_config_changed`]: crate::native::NativeStackCallbacks::chain_config_changed
	pub fn chain_config(
		&self,
		config: &str,
		database_directory: String,
	) -> Result<String, ChainConfigError> {
		let stored = futures::executor::block_on(self.stored(Path::new(&database_directory)));
		let kept = stored
			.inspect_err(|error| {
				tracing::warn!("writing the chain config without what the core read: {error}");
			})
			.unwrap_or_default();
		self.write_chain_config(config, &kept)
	}
}

impl StackServices {
	/// `config` with the stack's chains, and what `kept` holds for them,
	/// written in.
	fn write_chain_config(&self, config: &str, kept: &Kept) -> Result<String, ChainConfigError> {
		let malformed = |reason: String| ChainConfigError::Malformed { reason };
		let entries: Vec<Map<String, Value>> =
			serde_json::from_str(config).map_err(|error| malformed(error.to_string()))?;
		let (listed, unlisted): (Vec<&HostChain>, Vec<&HostChain>) =
			self.chains.iter().partition(|chain| {
				let chain_id = Some(chain.chain_id.as_str());
				entries
					.iter()
					.any(|entry| entry.get("chainId").and_then(Value::as_str) == chain_id)
			});
		let relay: &str = ChainIdentifier::Relay.into();
		let parent = listed.iter().copied().find(|chain| chain.role == relay);
		let mut taken = Vec::with_capacity(entries.len());
		let mut dropped = Vec::new();
		for mut entry in entries {
			let chain_id = entry
				.get("chainId")
				.and_then(Value::as_str)
				.ok_or_else(|| malformed("an entry has no string chainId".to_owned()))?;
			if let Some(chain) = self.chains.iter().find(|chain| chain.chain_id == chain_id) {
				self.write_stack_fields(chain, parent, &mut entry);
				if let Some(token) = kept.native_tokens.get(&chain.chain_id) {
					token.write_into(&mut entry);
				}
				if let Some(prefix) = kept.address_prefixes.get(&chain.chain_id) {
					prefix.write_into(&mut entry);
				}
				taken.push(entry);
			} else if let Some(chain) = repeated_chain(&listed, chain_id, &entry) {
				dropped.push((chain_id.to_owned(), chain));
			} else {
				taken.push(entry);
			}
		}
		for entry in &mut taken {
			let parent_id = entry.get("parentId").and_then(Value::as_str);
			if let Some((_, chain)) = dropped.iter().find(|(id, _)| Some(id.as_str()) == parent_id)
			{
				entry.insert("parentId".to_owned(), chain.chain_id.clone().into());
			}
		}
		for chain in unlisted {
			tracing::warn!(
				"the host's chain config has no entry {} for the stack's {} chain",
				chain.chain_id,
				chain.role,
			);
		}
		if let (Some(asset), Some(facts)) = (&self.payment_asset, &kept.payment_asset) {
			facts.write_into(asset, &mut taken);
		}
		Ok(serde_json::to_string(&taken).expect("JSON values always serialise"))
	}

	/// What the core database in `directory` keeps for these services'
	/// chains.
	async fn stored(&self, directory: &Path) -> Result<Kept, DbError> {
		use super::chain_property::ChainProperty;

		let db = Db::open(core_db_config(directory)).await?;
		let payment_asset = match PaymentAssetChains::of(self) {
			Some(chains) => chains.stored_facts(&db).await?,
			None => None,
		};
		Ok(Kept {
			payment_asset,
			native_tokens: NativeToken::stored(&db, &self.chains).await?,
			address_prefixes: AddressPrefix::stored(&db, &self.chains).await?,
		})
	}
}

/// What the core read from a stack's chains and keeps for its chain config.
#[derive(Default)]
struct Kept {
	/// The payment asset's facts, `None` when the core keeps none.
	payment_asset: Option<PaymentAssetFacts>,
	/// The chains' native tokens, by chain id.
	native_tokens: BTreeMap<String, NativeToken>,
	/// The chains' address prefixes, by chain id.
	address_prefixes: BTreeMap<String, AddressPrefix>,
}

/// The chain in `chains` with the genesis hash of the entry under `chain_id`,
/// which is not one of the stack's ids. A config writes the genesis hash as
/// `genesisHash`, or as the `chainId` of an entry without one.
fn repeated_chain<'a>(
	chains: &[&'a HostChain],
	chain_id: &str,
	entry: &Map<String, Value>,
) -> Option<&'a HostChain> {
	let genesis_hash = entry.get("genesisHash").and_then(Value::as_str).unwrap_or(chain_id);
	let genesis_hash = genesis_hash.strip_prefix("0x").unwrap_or(genesis_hash);
	chains
		.iter()
		.copied()
		.find(|chain| hex::encode(chain.genesis_hash).eq_ignore_ascii_case(genesis_hash))
}

impl StackServices {
	/// Writes into `entry` what the stack says of `chain`. `parent` is the
	/// stack's relay when the config has an entry under its id.
	fn write_stack_fields(
		&self,
		chain: &HostChain,
		parent: Option<&HostChain>,
		entry: &mut Map<String, Value>,
	) {
		entry.insert("genesisHash".to_owned(), hex::encode(chain.genesis_hash).into());
		let nodes: Vec<Value> =
			chain.rpc.iter().map(|url| json!({ "url": url, "name": url })).collect();
		entry.insert("nodes".to_owned(), nodes.into());
		entry.insert("nodeSelectionStrategy".to_owned(), "uniform".into());
		let relay: &str = ChainIdentifier::Relay.into();
		if chain.role == relay {
			entry.remove("parentId");
		} else if let Some(parent) = parent {
			entry.insert("parentId".to_owned(), parent.chain_id.clone().into());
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
