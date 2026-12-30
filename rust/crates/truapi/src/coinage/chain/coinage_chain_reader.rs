//! [`CoinageChainReader`]: everything that the coinage layer reads from its chain.

use std::sync::Arc;

use subxt::utils::H256;

use super::{CoinageChain, recycler_collection};
use crate::{
	chain::StorageWatchError,
	coinage::Exponent,
	runtime::{
		membership::{
			CollectionMember, MemberInclusion, MembersReadError, MembersReader, RingSnapshot,
			RingVrfPublicKey,
		},
		personhood::PersonhoodRing,
	},
};

/// Reads the chain that the layer runs on, which is the People chain.
///
/// Two pallets know a recycler entry. The members pallet knows in which ring its key is,
/// and the coinage pallet knows whether it was unloaded.
#[derive(Clone)]
pub struct CoinageChainReader {
	/// Reads the heads and the coinage pallet.
	pub coinage: Arc<dyn CoinageChain>,
	/// Reads the members pallet.
	pub members: Arc<dyn MembersReader>,
	/// The chain's genesis.
	pub genesis: H256,
	/// The coinage instance that the layer serves. It comes from the stack descriptor, as
	/// the one in the layer's parameters does. The oracle reads the chain before the layer
	/// has started, and has no parameters then.
	pub instance: u32,
}

/// A ring of recycler entries, which all have the same denomination.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RecyclerRing {
	/// The denomination.
	pub exponent: Exponent,
	/// The index of the ring among those of the denomination.
	pub index: u32,
}

impl CoinageChainReader {
	/// Whether and where each of `keys` is in a recycler ring of its denomination at `at`.
	pub async fn recycler_inclusions(
		&self,
		at: H256,
		keys: &[(Exponent, RingVrfPublicKey)],
	) -> Result<Vec<Option<MemberInclusion>>, StorageWatchError> {
		let member = |(exponent, key): &(Exponent, RingVrfPublicKey)| CollectionMember {
			collection: recycler_collection(self.instance, exponent.to_chain()),
			key: *key,
		};
		let members: Vec<CollectionMember> = keys.iter().map(member).collect();
		self.members.member_inclusions(self.genesis, at, &members).await
	}

	/// The keys and the revision of `ring` at `at`.
	pub async fn read_recycler_ring(
		&self,
		at: H256,
		ring: RecyclerRing,
	) -> Result<RingSnapshot, MembersReadError> {
		let collection = recycler_collection(self.instance, ring.exponent.to_chain());
		self.members.read_ring_snapshot(self.genesis, at, collection, ring.index).await
	}

	/// The keys and the revision of the personhood ring `ring` at `at`.
	pub async fn read_personhood_ring(
		&self,
		at: H256,
		ring: PersonhoodRing,
	) -> Result<RingSnapshot, MembersReadError> {
		let collection = ring.collection.ring_collection();
		self.members.read_ring_snapshot(self.genesis, at, collection, ring.index).await
	}
}
