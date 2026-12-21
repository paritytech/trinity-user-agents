//! Chain capabilities shared by host services: heads, block data, storage
//! watches, transaction validation and submission, and contract calls.
//!
//! Each capability is its own trait, and a consumer takes only the ones it
//! uses as `Arc<dyn …>`. Every method names the chain by its genesis hash, so
//! one implementation serves every chain. The runtime's `ChainRuntime`
//! implements all of them over its per-chain clients: heads, validation,
//! storage watches and reads of blocks the follow hub pins go through the
//! hub's shared chainHead follow, blocks the hub cannot report go through the
//! legacy JSON-RPC methods, which reach any block the node still keeps, and
//! submission goes through the shared chainHead client.
//!
//! Contract calls are the exception: a [`RuntimeApiCaller`] is taken as
//! `&mut impl` and its transport selects the chain and block, and an
//! [`EvmContractCaller`] prepares and executes writes on the one chain it
//! was built for.
//!
//! `Ok(None)` means the node knows the block, or the extrinsic in it, does
//! not exist. A read the node cannot serve, such as the body or events of a
//! block it has pruned, or any read over a closed connection, is an `Err`.
//! Blocks and extrinsics are hashed with Blake2-256, the `BlakeTwo256`
//! hasher of every chain the core talks to; a chain with another hasher needs
//! a different implementation.

use sp_crypto_hashing::blake2_256;
use subxt::utils::H256;

mod account_nonces;
mod block_backend;
mod extrinsic;
mod heads;
mod mortality;
mod nonce_tracker;
mod runtime_api;
mod storage_watch;
mod subxt_chain;
mod tx_submitter;
mod tx_validator;

pub use crate::evm_contract::{EvmContractCaller, EvmContractError, PreparedEvmTransaction};
pub use account_nonces::AccountNonces;
pub use block_backend::{BlockBackend, DispatchOutcome};
pub use extrinsic::{
	AS_PGAS, AS_RESOURCES, CallDecodeError, DEFAULT_MORTALITY_PERIOD, DecodedCall, ExtensionError,
	ExtrinsicBuildError, ExtrinsicBuilder, ExtrinsicOrigin, ExtrinsicService, ExtrinsicServiceDeps,
	ExtrinsicVersion, ExtrinsicVersionError, HostTransaction, InheritedImplication,
	IntoMortalError, PreencodedCallArgs, SubstrateSigner, TransactionExtension, UnfitVersion,
	runtime_metadata_bytes,
};
pub use heads::{ChainHeads, HeadEvent, Heads};
pub use mortality::{MortalExtrinsic, Mortality, MortalityError};
pub use nonce_tracker::NonceTracker;
pub use runtime_api::{RpcClientAtBlock, RuntimeApiCaller};
pub use storage_watch::{
	DecodableAtBlock, DecodedEntryChanges, RawStorageChanges, RuntimeAtBlock, StorageEntryName,
	StorageSnapshot, StorageWatchError, WatchedHead, WatchedStorage,
};
pub use tx_submitter::{TxSubmitter, WatchEvent};
pub use tx_validator::TxValidator;

#[cfg(test)]
pub use crate::evm_contract::{
	ContractResult, ExecReturnValue, RawDispatchError, StorageDeposit, Weight,
};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub use tests::{
	Node, bundled_paseo_next_v2, extrinsic_service_over_node, extrinsic_service_serving,
	live_asset_hub, live_asset_hub_genesis, live_chain, live_chains, method_count, serve,
	tokio_spawner,
};

/// An encoded extrinsic, ready to submit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedExtrinsic {
	bytes: Vec<u8>,
}

impl EncodedExtrinsic {
	/// Wrap a fully encoded extrinsic, including its compact length prefix.
	pub fn new(bytes: Vec<u8>) -> Self {
		Self { bytes }
	}

	/// The encoded extrinsic.
	pub fn bytes(&self) -> &[u8] {
		&self.bytes
	}

	/// The extrinsic's Blake2-256 hash, as reported in blocks and
	/// transaction pools.
	pub fn hash(&self) -> H256 {
		H256(blake2_256(&self.bytes))
	}
}

/// A block identified by both its hash and its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HashAndNumber {
	/// Block hash.
	pub hash: H256,
	/// Block number.
	pub number: u64,
}
