//! A [`WatchedStorage`] whose every watch a test scripts by hand, over the
//! Paseo Asset Hub Next runtime.

use std::sync::{Arc, Mutex};

use futures::{
	StreamExt,
	channel::mpsc::{UnboundedSender, unbounded},
	stream::BoxStream,
};
use parity_scale_codec::Decode;
use subxt::{ArcMetadata, client::OnlineClientAtBlock, config::SubstrateConfig, utils::H256};

use crate::{
	chain::{
		HashAndNumber, Node, RawStorageChanges, StorageSnapshot, WatchedHead, WatchedStorage, serve,
	},
	chain_runtime::{ChainRuntime, RuntimeFailure},
	time::{ManualTimer, Timer},
};

/// Metadata of Paseo Asset Hub Next at spec 3004000.
pub const ASSET_HUB_METADATA_BYTES: &[u8] =
	include_bytes!("../../tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale");

/// [`ASSET_HUB_METADATA_BYTES`], decoded.
pub fn asset_hub_metadata() -> ArcMetadata {
	let prefixed =
		frame_metadata::RuntimeMetadataPrefixed::decode(&mut &ASSET_HUB_METADATA_BYTES[..])
			.expect("undecodable Asset Hub metadata fixture");
	let metadata =
		subxt::Metadata::try_from(prefixed).expect("Asset Hub fixture is not subxt metadata");
	ArcMetadata::from(metadata)
}

/// A watch the code under test started: the raw keys of the watch, and the
/// channel a test reports their changes on.
pub struct WatchAnnouncement {
	/// The watched raw storage keys, in order.
	pub keys: Vec<Vec<u8>>,
	/// Where a test sends the changes of `keys`.
	pub changes: UnboundedSender<Result<RawStorageChanges, RuntimeFailure>>,
}

/// Storage that announces each watch on a channel instead of reading a chain.
/// The client for encoding keys comes from a scripted node serving the Asset
/// Hub runtime.
pub struct AnnouncingWatchedStorage {
	chain: ChainRuntime,
	announcements: Mutex<UnboundedSender<WatchAnnouncement>>,
	/// The clock every sleep of the code under test waits on.
	pub timer: Arc<ManualTimer>,
}

impl AnnouncingWatchedStorage {
	/// Storage announcing every watch it opens on `announcements`.
	pub fn new(announcements: UnboundedSender<WatchAnnouncement>) -> Self {
		let mut node = Node::new(3, 5);
		node.metadata = ASSET_HUB_METADATA_BYTES;
		let (_node, _provider, chain) = serve(node);
		Self {
			chain,
			announcements: Mutex::new(announcements),
			timer: Arc::new(ManualTimer::default()),
		}
	}
}

#[async_trait::async_trait]
impl WatchedStorage for AnnouncingWatchedStorage {
	async fn client_at_finalized_head(
		&self,
		genesis: H256,
	) -> Result<OnlineClientAtBlock<SubstrateConfig>, RuntimeFailure> {
		self.chain.client_at_finalized_head(genesis).await
	}

	async fn client_at(
		&self,
		genesis: H256,
		at: HashAndNumber,
	) -> Result<OnlineClientAtBlock<SubstrateConfig>, RuntimeFailure> {
		self.chain.client_at(genesis, at).await
	}

	async fn watch_raw_key_changes(
		&self,
		_genesis: H256,
		_head: WatchedHead,
		keys: Vec<Vec<u8>>,
	) -> Result<BoxStream<'static, Result<RawStorageChanges, RuntimeFailure>>, RuntimeFailure> {
		let (changes, reported) = unbounded();
		self.announcements
			.lock()
			.unwrap()
			.unbounded_send(WatchAnnouncement { keys, changes })
			.expect("test stopped listening for watches");
		Ok(reported.boxed())
	}

	async fn read_raw_keys_at(
		&self,
		_genesis: H256,
		_at: H256,
		_keys: Vec<Vec<u8>>,
	) -> Result<StorageSnapshot, RuntimeFailure> {
		Err(RuntimeFailure::host_failure("test", "this fake only watches"))
	}

	fn timer(&self) -> Arc<dyn Timer> {
		self.timer.clone()
	}
}
