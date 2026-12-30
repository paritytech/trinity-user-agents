//! What a stack's chains say of themselves, read before a host first runs the
//! stack: for a build to ship beside its copy of the stack, or by the import of
//! a stack no build ships.

use core::{ops::ControlFlow, time::Duration};
use std::{
	collections::{BTreeMap, HashMap},
	sync::{Arc, OnceLock},
};

use serde::{Deserialize, Serialize};
use subxt::utils::H256;

use truapi_provider::{ChainSource, EmbeddedChainProvider};
use url::Url;

use super::{
	HostChain, StackMismatch, StackServices,
	chain_facts::{ChainFacts, Token},
	native_token::NativeToken,
	payment_asset::PaymentAsset,
	payment_asset_reads::{IssuedPaymentAsset, PaymentAssetFacts, PaymentAssetReadError},
};
use crate::{
	Spawner,
	chain_runtime::{ChainRuntime, GenesisCheck, GenesisHashes, HostChainProvider, RuntimeFailure},
	ss58::AddressPrefix,
	store::{Db, DbError},
	time::{self, RealTimer, Timer},
};

/// How many times [`StackChainFacts::read_from_nodes`] asks the nodes of a
/// chain that does not answer.
const ROUNDS: usize = 3;

/// The pause before the nodes of a chain are asked again.
const ROUND_PAUSE: Duration = Duration::from_secs(1);

/// What a stack's chains say of themselves, as a host build ships it for its
/// own stack and as an import stores it for the stack it imports.
///
/// It has the chains' address prefixes, which a running core does not read, and
/// the tokens a host uses until the core has read the chains. They stay in use
/// after a testnet restarts from genesis, because it keeps its tokens and a
/// host would otherwise have no payment asset until the core has read the new
/// chains.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct StackChainFacts {
	/// The stack's id, as its link gives it.
	stack: String,
	/// By the chain's role, such as `People`.
	chains: BTreeMap<String, ChainEntry>,
	#[serde(skip_serializing_if = "Option::is_none")]
	payment_asset: Option<PaymentAssetEntry>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(Debug, PartialEq))]
struct ChainEntry {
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
struct PaymentAssetEntry {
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
	/// A chain gave another genesis hash than the stack names for it, as after
	/// it restarted.
	#[error("{0}")]
	WrongGenesis(StackMismatch),
	/// A chain did not answer, or not with what the read needs.
	#[error("the {role} chain cannot be read: {failure}")]
	Chain {
		/// The chain's role in the stack.
		role: String,
		/// Why it could not be read.
		failure: RuntimeFailure,
	},
	/// A chain could not be read in time.
	#[error("the {role} chain could not be read within {}s", waited.as_secs())]
	TimedOut {
		/// The chain's role in the stack.
		role: String,
		/// How long the read waited.
		waited: Duration,
	},
	/// The payment asset could not be read from the chain that issues it.
	#[error("the payment asset cannot be read: {0}")]
	PaymentAsset(#[from] Box<PaymentAssetReadError>),
}

impl ChainFactsReadError {
	/// Whether the chain answered, and either is another chain than the stack
	/// names or has no payment asset the core can use.
	///
	/// Another of its nodes may still answer right.
	pub fn is_permanent(&self) -> bool {
		match self {
			Self::WrongGenesis(_) => true,
			Self::PaymentAsset(cause) => cause.is_permanent(),
			Self::Chain { .. } | Self::TimedOut { .. } => false,
		}
	}
}

impl StackChainFacts {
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

	/// Reads the facts of every chain of `services`, and of their payment
	/// asset, over the RPC nodes `services` lists, on `spawner`'s runtime.
	///
	/// Asks the nodes of each chain in a random order, so the hosts on a stack
	/// spread over them. A chain whose node fails is read from its next one,
	/// while the others keep what they have. When all of its nodes failed, they
	/// are asked again after a second, up to three times in all. Dropping the
	/// future stops the read, but a connection that is being opened can outlast
	/// it.
	///
	/// Fails if a chain or the payment asset cannot be read, or not within
	/// `limit`. The failure is permanent only when every node gave a permanent
	/// one, and then none is asked again. Leaves out a token the chain's spec
	/// does not name and an address prefix its runtime does not declare.
	///
	/// # Panics
	///
	/// If `services` lists no chain, or a chain with no node or one whose URL
	/// does not parse, which no stack the core runs does, or if `spawner`'s
	/// runtime shuts down before the read ends.
	pub async fn read_from_nodes(
		mut services: StackServices,
		limit: Duration,
		spawner: Spawner,
	) -> Result<Self, ChainFactsReadError> {
		use futures::FutureExt;
		use rand::seq::SliceRandom;

		for chain in &mut services.chains {
			chain.rpc.shuffle(&mut rand::thread_rng());
		}
		let connections = spawner.clone();
		let connect = move |chain: &HostChain, node: usize| {
			let url: Url = chain.rpc[node].parse().expect("a descriptor's URLs parse; qed");
			let provider = EmbeddedChainProvider::builder()
				.chain(chain.genesis_hash, ChainSource::rpc_node(url))
				.build();
			let provider = Arc::new(HostChainProvider::new(Arc::new(provider)));
			ChainRuntime::new(provider, connections.clone())
		};
		let read = async move { Self::read(&services, limit, &RealTimer, connect).await };
		// Dialing needs a Tokio runtime, and a native host polls from outside one.
		let (task, facts) = read.remote_handle();
		spawner.spawn(task);
		facts.await
	}

	/// [`Self::read_from_nodes`], pausing on `timer`, with `connect` giving the
	/// runtime to read a chain over from the chain and the number of its node.
	async fn read(
		services: &StackServices,
		limit: Duration,
		timer: &dyn Timer,
		connect: impl Fn(&HostChain, usize) -> ChainRuntime,
	) -> Result<Self, ChainFactsReadError> {
		let (issued, connect) = (&IssuedPaymentAsset::of(services), &connect);
		let reads = services.chains.iter().map(|chain| async move {
			let read = read_with_retries(chain, issued.as_ref(), timer, connect);
			let timed_out =
				|| ChainFactsReadError::TimedOut { role: chain.role.clone(), waited: limit };
			let read = time::within(limit, read).await.ok_or_else(timed_out)??;
			Ok::<_, ChainFactsReadError>((chain.role.clone(), read))
		});
		let stack = services.stack_id().expect("a stack the core runs has chains; qed").to_owned();
		let mut facts = Self { stack, chains: BTreeMap::new(), payment_asset: None };
		for (role, read) in futures::future::try_join_all(reads).await? {
			facts.chains.insert(role, read.chain);
			facts.payment_asset = facts.payment_asset.or(read.payment_asset);
		}
		Ok(facts)
	}

	/// The facts `db` keeps for the stack of `services`, which its import
	/// stored.
	///
	/// `None` for a stack no import stored facts for. Facts that no longer parse
	/// are logged and count as none.
	pub async fn stored(db: &Db, services: &StackServices) -> Result<Option<Self>, DbError> {
		use rusqlite::OptionalExtension;

		let Some(stack_id) = services.stack_id().map(str::to_owned) else {
			return Ok(None);
		};
		let file: Option<String> = db
			.read(move |conn| {
				Ok(conn.query_row(STORED_FACTS, [stack_id], |row| row.get(0)).optional()?)
			})
			.await?;
		Ok(file.and_then(|file| {
			Self::parse(file.as_bytes())
				.inspect_err(|error| tracing::warn!("ignoring an import's chain facts: {error}"))
				.ok()
		}))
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
		services.stack_id() == Some(&self.stack) &&
			services.payment_asset.as_ref().is_none_or(is_paid_in)
	}

	/// Whether these facts are all that a read of `services` gives.
	pub fn cover(&self, services: &StackServices) -> bool {
		let has_facts = |chain: &HostChain| self.chains.contains_key(&chain.role);
		self.describes(services) && services.chains.iter().all(has_facts)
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
			.filter(|chain| chain.stack_id == self.stack)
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
	WHERE stack_id = ?1
"#;

const STORE_FACTS: &str = r#"
	INSERT INTO imported_chain_facts (stack_id, facts)
	VALUES (?1, ?2)
	ON CONFLICT (stack_id) DO UPDATE
	SET facts = excluded.facts
"#;

/// What one chain says of itself, and of the payment asset when it issues it.
struct ChainRead {
	chain: ChainEntry,
	payment_asset: Option<PaymentAssetEntry>,
}

/// What `chain` says of itself, and of the asset `issued` when it issues it.
///
/// Asks the nodes `connect` gives for the chain, up to [`ROUNDS`] times.
async fn read_with_retries(
	chain: &HostChain,
	issued: Option<&IssuedPaymentAsset>,
	timer: &dyn Timer,
	connect: impl Fn(&HostChain, usize) -> ChainRuntime,
) -> Result<ChainRead, ChainFactsReadError> {
	let issued = issued.filter(|issued| issued.asset().issuer_chain_id == chain.chain_id);
	let connect = &connect;
	let mut rounds = 0;
	let ask_every_node = || {
		rounds += 1;
		let may_retry = rounds < ROUNDS;
		async move {
			let nodes = (0..chain.rpc.len()).map(|node| connect(chain, node));
			match read_from_any(chain, issued, nodes).await {
				Err(error) if may_retry && !error.is_permanent() => ControlFlow::Continue(()),
				result => ControlFlow::Break(result),
			}
		}
	};
	time::retry_on(timer, ask_every_node, |()| ROUND_PAUSE).await
}

/// What the first of `nodes` that can be read says of `chain`.
///
/// A node that still syncs lacks an asset the others have, so the failure is
/// permanent only when every node gave a permanent one.
async fn read_from_any(
	chain: &HostChain,
	issued: Option<&IssuedPaymentAsset>,
	nodes: impl Iterator<Item = ChainRuntime>,
) -> Result<ChainRead, ChainFactsReadError> {
	let mut failure: Option<ChainFactsReadError> = None;
	for node in nodes {
		match read_from(chain, issued, node).await {
			Ok(read) => return Ok(read),
			Err(error) => {
				tracing::warn!("a chain of the stack was not read: {error}");
				failure = failure.filter(|earlier| !earlier.is_permanent()).or(Some(error));
			},
		}
	}
	Err(failure.expect("a descriptor's chain lists a node; qed"))
}

/// What `node` says of `chain`.
async fn read_from(
	chain: &HostChain,
	issued: Option<&IssuedPaymentAsset>,
	node: ChainRuntime,
) -> Result<ChainRead, ChainFactsReadError> {
	let answer = Arc::new(WrongAnswer::default());
	let node = node.checking_genesis(answer.clone());
	let named = chain.genesis_hash;
	let facts = ChainEntry::read(&named, &node).await.map_err(|failure| {
		let role = chain.role.clone();
		match answer.0.get() {
			Some(&answered) => ChainFactsReadError::WrongGenesis(StackMismatch::GenesisHash {
				role,
				named,
				answered,
			}),
			None => ChainFactsReadError::Chain { role, failure },
		}
	})?;
	let payment_asset = match issued {
		Some(issued) => Some(PaymentAssetEntry::read(issued, &node).await?),
		None => None,
	};
	Ok(ChainRead { chain: facts, payment_asset })
}

/// The genesis hash a node gave, when it is not the one the stack names.
#[derive(Default)]
struct WrongAnswer(OnceLock<[u8; 32]>);

impl GenesisCheck for WrongAnswer {
	fn chain_answered(&self, GenesisHashes { named, answered }: GenesisHashes) {
		if answered != named {
			// A later connection to the same node says nothing new.
			let _ = self.0.set(answered);
		}
	}
}

impl ChainEntry {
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

impl PaymentAssetEntry {
	/// The asset `issued`, with what the chain that issues it says of it, read
	/// over `chain`.
	async fn read(
		issued: &IssuedPaymentAsset,
		chain: &ChainRuntime,
	) -> Result<Self, ChainFactsReadError> {
		let facts = issued.read(chain).await.map_err(Box::new)?;
		let PaymentAsset { pallet, id, issuer_para_id, .. } = issued.asset().clone();
		Ok(Self { pallet, id, issuer_para_id, facts })
	}

	/// Whether `asset` is the one these facts describe.
	fn is(&self, asset: &PaymentAsset) -> bool {
		(&self.pallet, self.id, self.issuer_para_id) ==
			(&asset.pallet, asset.id, asset.issuer_para_id)
	}
}

#[cfg(test)]
mod tests;
