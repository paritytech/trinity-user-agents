//! What a stack's chains say of themselves, read before a host first runs the
//! stack: for a build to ship beside its copy of the stack, or by the import of
//! a stack no build ships.

use core::time::Duration;
use std::{
	collections::{BTreeMap, HashMap},
	sync::Arc,
};

use futures::channel::oneshot;
use serde::{Deserialize, Serialize};
use subxt::utils::H256;

use super::{
	StackServices,
	chain_facts::{ChainFacts, Token},
	native_token::NativeToken,
	payment_asset::PaymentAsset,
	payment_asset_reads::{IssuedPaymentAsset, PaymentAssetFacts, PaymentAssetReadError},
	rpc_nodes::RpcNodes,
};
use crate::{
	Spawner,
	chain_runtime::{
		ChainRuntime, GenesisCheck, GenesisHashes, HostChainProvider, RuntimeChainProvider,
		RuntimeFailure,
	},
	platform::ChainProvider,
	ss58::AddressPrefix,
	store::{Db, DbError},
	time,
};

/// How often [`BundledChainFacts::read_from_nodes`] tries, each time from every
/// chain's next node, since a node that connects may still not answer.
const ATTEMPTS: usize = 3;

/// What a stack's chains say of themselves, as a host build ships it for its
/// own stack and as an import stores it for the stack it imports.
///
/// It has each chain's address prefix, which a running core does not read, and
/// the tokens a host uses until the core has read the chains. They stay in use
/// after a testnet restarts from genesis, because it keeps its tokens and a
/// host would otherwise have no payment asset until the core has read the new
/// chains.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct BundledChainFacts {
	/// The stack's id, as its link gives it.
	stack: String,
	/// By the chain's role, such as `People`.
	chains: BTreeMap<String, BundledChain>,
	#[serde(skip_serializing_if = "Option::is_none")]
	payment_asset: Option<BundledPaymentAsset>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(Debug, PartialEq))]
struct BundledChain {
	#[serde(skip_serializing_if = "Option::is_none")]
	native_token: Option<Token>,
	#[serde(skip_serializing_if = "Option::is_none")]
	address_prefix: Option<AddressPrefix>,
}

/// The payment asset as the descriptor names it, with what the chain that
/// issues it says of it.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(Debug, PartialEq))]
struct BundledPaymentAsset {
	pallet: String,
	id: u32,
	issuer_para_id: u32,
	#[serde(flatten)]
	facts: PaymentAssetFacts,
}

/// Why the facts could not be read.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum ChainFactsReadError {
	/// A chain did not answer, or runs under another genesis hash.
	#[error("the {role} chain cannot be read: {failure}")]
	Chain {
		/// The chain's role in the stack.
		role: String,
		/// Why it could not be read.
		failure: RuntimeFailure,
	},
	/// The chains did not all answer in time.
	#[error("the chains did not answer within {}s", waited.as_secs())]
	TimedOut {
		/// How long the last attempt waited.
		waited: Duration,
	},
	/// The payment asset could not be read from the chain that issues it.
	#[error("the payment asset cannot be read")]
	PaymentAsset(#[from] Box<PaymentAssetReadError>),
}

impl BundledChainFacts {
	/// The facts in `file`, as [`Self::to_file`] writes them.
	///
	/// Fails when `file` is not such JSON, a token in it is outside the limits
	/// [`Token`] names, or an address prefix in it is beyond what SS58 holds.
	pub fn parse(file: &[u8]) -> Result<Self, serde_json::Error> {
		serde_json::from_slice(file)
	}

	/// These facts as the JSON file a host build ships.
	pub fn to_file(&self) -> String {
		let json = serde_json::to_string_pretty(self);
		json.expect("maps with string keys serialize; qed") + "\n"
	}

	/// Reads the facts of every chain of `services`, those of the stack
	/// `stack_id`, and of its payment asset, over `provider`.
	///
	/// Fails if a chain or the payment asset cannot be read, without trying
	/// again. Leaves out a token the chain's spec does not name and an address
	/// prefix its runtime does not declare.
	pub async fn read(
		stack_id: String,
		services: &StackServices,
		provider: Arc<dyn ChainProvider>,
		spawner: Spawner,
	) -> Result<Self, ChainFactsReadError> {
		Self::read_over(stack_id, services, Arc::new(HostChainProvider::new(provider)), spawner)
			.await
	}

	/// [`Self::read`] over the RPC nodes `services` lists, on `spawner`'s
	/// runtime.
	///
	/// Starts at a random node of each chain, so the hosts on a stack spread
	/// over them, and moves on from one it cannot reach. Makes up to three
	/// attempts, each from the next node and no longer than `attempt_timeout`,
	/// and fails as the last one did.
	/// Dropping the future stops the read.
	pub async fn read_from_nodes(
		stack_id: String,
		services: StackServices,
		attempt_timeout: Duration,
		spawner: Spawner,
	) -> Result<Self, ChainFactsReadError> {
		let (answer, read) = oneshot::channel();
		let connections = spawner.clone();
		// Dialing needs a Tokio runtime, and a native host polls from outside one.
		let _task = spawner.create_task(async move {
			let first_node: usize = rand::random();
			let mut attempt = 1;
			let facts = loop {
				let nodes =
					RpcNodes::starting_at(first_node.wrapping_add(attempt), &services.chains);
				let read =
					Self::read(stack_id.clone(), &services, Arc::new(nodes), connections.clone());
				let read = time::within(attempt_timeout, read)
					.await
					.unwrap_or(Err(ChainFactsReadError::TimedOut { waited: attempt_timeout }));
				match read {
					Err(error) if attempt < ATTEMPTS => {
						tracing::warn!("reading the stack's chains again: {error}");
						attempt += 1;
					},
					read => break read,
				}
			};
			// The caller may have stopped waiting.
			let _ = answer.send(facts);
		});
		read.await.expect("the task answers before it ends; qed")
	}

	async fn read_over(
		stack_id: String,
		services: &StackServices,
		provider: Arc<dyn RuntimeChainProvider>,
		spawner: Spawner,
	) -> Result<Self, ChainFactsReadError> {
		let chain = &ChainRuntime::new(provider, spawner).checking_genesis(Arc::new(NobodyToTell));
		let chains = services.chains.iter().map(|host_chain| async move {
			let read = BundledChain::read(&host_chain.genesis_hash, chain).await;
			let role = host_chain.role.clone();
			match read {
				Ok(read) => Ok((role, read)),
				Err(failure) => Err(ChainFactsReadError::Chain { role, failure }),
			}
		});
		let chains: BTreeMap<String, BundledChain> =
			futures::future::try_join_all(chains).await?.into_iter().collect();
		let payment_asset = match IssuedPaymentAsset::of(services) {
			Some(issued) => {
				let facts = issued.read(chain).await.map_err(Box::new)?;
				let PaymentAsset { pallet, id, issuer_para_id, .. } = issued.asset().clone();
				Some(BundledPaymentAsset { pallet, id, issuer_para_id, facts })
			},
			None => None,
		};
		Ok(Self { stack: stack_id, chains, payment_asset })
	}

	/// The facts `db` keeps for the stack of `services`, which its import
	/// stored.
	///
	/// `None` for a stack no import stored facts for. Facts that no longer parse
	/// are logged and count as none.
	pub async fn stored(db: &Db, services: &StackServices) -> Result<Option<Self>, DbError> {
		let files = db
			.read(|conn| {
				let mut statement = conn.prepare(STORED_FACTS)?;
				let files = statement.query_map([], |row| row.get(0))?;
				Ok(files.collect::<rusqlite::Result<Vec<String>>>()?)
			})
			.await?;
		let mut facts = files.iter().filter_map(|file| {
			Self::parse(file.as_bytes())
				.inspect_err(|error| tracing::warn!("ignoring an import's chain facts: {error}"))
				.ok()
		});
		Ok(facts.find(|facts| facts.is_of_stack(services)))
	}

	/// Keeps these facts in `db`, in place of any it keeps for their stack.
	pub async fn store(&self, db: &Db) -> Result<(), DbError> {
		let (stack_id, file) = (self.stack.clone(), self.to_file());
		db.write(move |tx| {
			tx.execute(STORE_FACTS, [stack_id, file])?;
			Ok(())
		})
		.await
	}

	/// Whether these facts are of the stack of `services` and of its payment
	/// asset, if it has one.
	pub fn describes(&self, services: &StackServices) -> bool {
		let is_paid_in = |asset| self.payment_asset.as_ref().is_some_and(|own| own.is(asset));
		self.is_of_stack(services) && services.payment_asset.as_ref().is_none_or(is_paid_in)
	}

	fn is_of_stack(&self, services: &StackServices) -> bool {
		services.chains.iter().any(|chain| chain.is_of_stack(&self.stack))
	}

	/// What these facts say of the chains of `services`, by
	/// [`HostChain::chain_id`](super::HostChain::chain_id).
	///
	/// The chains of another stack have none, and a payment asset that
	/// `services` does not name is left out.
	pub fn facts_of(&self, services: &StackServices) -> HashMap<String, ChainFacts> {
		let mut facts: HashMap<String, ChainFacts> = services
			.chains
			.iter()
			.filter(|chain| chain.is_of_stack(&self.stack))
			.filter_map(|chain| {
				Some((chain.chain_id.clone(), self.chains.get(&chain.role)?.facts()))
			})
			.collect();
		if let Some(asset) = &services.payment_asset &&
			let Some(bundled) = self.payment_asset.as_ref().filter(|bundled| bundled.is(asset)) &&
			let Some(chain) = facts.get_mut(&asset.chain_id)
		{
			chain.payment_asset = Some(bundled.facts.held_asset(asset));
		}
		facts
	}
}

const STORED_FACTS: &str = r#"
	SELECT facts
	FROM imported_chain_facts
"#;

const STORE_FACTS: &str = r#"
	INSERT INTO imported_chain_facts (stack_id, facts)
	VALUES (?1, ?2)
	ON CONFLICT (stack_id) DO UPDATE
	SET facts = excluded.facts
"#;

/// Hears the genesis hash each chain gives. The read itself fails on a wrong
/// one, so nothing else has to know.
struct NobodyToTell;

impl GenesisCheck for NobodyToTell {
	fn chain_answered(&self, _: GenesisHashes) {}
}

impl BundledChain {
	/// What the chain with `genesis_hash` says of itself, read over `chain`.
	async fn read(genesis_hash: &[u8; 32], chain: &ChainRuntime) -> Result<Self, RuntimeFailure> {
		use crate::chain::WatchedStorage;

		let properties = chain.spec_properties("chain_spec_properties", genesis_hash).await?;
		let client = chain.client_at_finalized_head(H256(*genesis_hash)).await?;
		Ok(Self {
			native_token: NativeToken::from_properties(&properties).map(Token::from),
			address_prefix: AddressPrefix::declared_by(&client.metadata()),
		})
	}

	fn facts(&self) -> ChainFacts {
		ChainFacts {
			native_token: self.native_token.clone(),
			address_prefix: self.address_prefix.map(u16::from),
			payment_asset: None,
		}
	}
}

impl BundledPaymentAsset {
	/// Whether `asset` is the one these facts describe.
	fn is(&self, asset: &PaymentAsset) -> bool {
		(&self.pallet, self.id, self.issuer_para_id) ==
			(&asset.pallet, asset.id, asset.issuer_para_id)
	}
}

#[cfg(test)]
mod tests;
