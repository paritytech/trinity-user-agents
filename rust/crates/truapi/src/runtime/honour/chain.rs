//! The People chain's `Honour` pallet: its contexts, the points a vote or a
//! clear reads, and the `bestow` and `clear` calls with their `HonourAuth`
//! proof.

use parity_scale_codec::Decode;
use scale_info::TypeDef;
use sp_crypto_hashing::{blake2_128, twox_128, twox_256};
use subxt::ext::scale_encode::EncodeAsType;
use truapi::latest::HonourDirection;

use crate::{
	chain::{ExtensionError, InheritedImplication, TransactionExtension},
	runtime::statement_allowance::{
		ChainStateError, PersonhoodSigner, StatementAllowanceError, extension::Metadata,
		ring::RingParams, rpc::RpcClient, slot,
	},
};

const PALLET: &str = "Honour";
const POINT_CONTEXT_PREFIX: &[u8] = b"pop:polkadot.network/honour/point:";
const SUBJECT_CONTEXT_PREFIX: &[u8] = b"pop:polkadot.network/honour/subject:";

/// What a used point stores in `Honour.Points`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PointInfo {
	/// The point holds a vote.
	Vote {
		/// The subject id the point votes on.
		subject: [u8; 32],
		/// The user's alias for that subject.
		subject_alias: [u8; 32],
		/// The direction of the vote.
		direction: HonourDirection,
		/// When the vote was cast, in seconds since the Unix epoch.
		last_used_at: u64,
	},
	/// The user cleared the point's vote.
	Cleared {
		/// When the vote was cleared, in seconds since the Unix epoch.
		cleared_at: u64,
	},
}

impl PointInfo {
	/// When the point was last used, which starts its freeze.
	pub fn last_used_at(&self) -> u64 {
		match self {
			Self::Vote { last_used_at, .. } => *last_used_at,
			Self::Cleared { cleared_at } => *cleared_at,
		}
	}
}

/// Whether the runtime has `clear`, which comes with the change of
/// direction through the point that holds a vote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HonourRuntime {
	/// A vote cannot be cleared or change its direction.
	WithoutClear,
	/// A vote can be cleared or change its direction.
	WithClear,
}

/// How `Honour.Points` encodes its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PointsLayout {
	/// Every point holds a vote, stored as a struct.
	Struct,
	/// An enum of a vote or a cleared point.
	Enum,
}

/// A vote in `Honour.Points`, in the pallet's field order.
#[derive(Decode)]
struct StoredVote {
	subject: [u8; 32],
	subject_alias: [u8; 32],
	direction: PalletDirection,
	last_used_at: u64,
}

/// `Honour.Points` values of the [`PointsLayout::Enum`] layout.
#[derive(Decode)]
enum StoredPoint {
	Active(StoredVote),
	Cleared { cleared_at: u64 },
}

impl From<StoredVote> for PointInfo {
	fn from(vote: StoredVote) -> Self {
		Self::Vote {
			subject: vote.subject,
			subject_alias: vote.subject_alias,
			direction: vote.direction.into(),
			last_used_at: vote.last_used_at,
		}
	}
}

/// The pallet's `Direction`, in its variant order.
#[derive(Clone, Copy, Decode, EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
enum PalletDirection {
	Honourable,
	Dishonourable,
}

impl From<HonourDirection> for PalletDirection {
	fn from(direction: HonourDirection) -> Self {
		match direction {
			HonourDirection::Up => Self::Honourable,
			HonourDirection::Down => Self::Dishonourable,
		}
	}
}

impl From<PalletDirection> for HonourDirection {
	fn from(direction: PalletDirection) -> Self {
		match direction {
			PalletDirection::Honourable => Self::Up,
			PalletDirection::Dishonourable => Self::Down,
		}
	}
}

/// The context a subject's alias is derived in.
pub fn subject_context(subject: &[u8; 32]) -> [u8; 32] {
	twox_256(&[SUBJECT_CONTEXT_PREFIX, subject].concat())
}

/// The context a point's alias is derived in.
pub fn point_context(point: u8) -> [u8; 32] {
	twox_256(&[POINT_CONTEXT_PREFIX, &[point]].concat())
}

/// The `Honour` pallet of one People chain, with the constants its runtime
/// declares.
pub struct HonourChain<'a> {
	rpc: &'a RpcClient,
	layout: PointsLayout,
	/// Whether the runtime has `clear`.
	pub runtime: HonourRuntime,
	/// Seconds a used point stays frozen.
	pub point_freeze: u64,
}

impl<'a> HonourChain<'a> {
	/// The pallet on the chain `metadata` describes, or `None` when the
	/// runtime has no `Honour` pallet.
	pub fn new(rpc: &'a RpcClient, metadata: &Metadata) -> Option<Self> {
		let point_freeze = metadata.constant_u128(PALLET, "PointFreezeDuration").ok()?;
		let points_type = metadata.storage_value_type(PALLET, "Points")?;
		let layout = match metadata.registry().resolve(points_type)?.type_def {
			TypeDef::Variant(_) => PointsLayout::Enum,
			_ => PointsLayout::Struct,
		};
		let runtime = match metadata.call_indices(PALLET, "clear") {
			Ok(_) => HonourRuntime::WithClear,
			Err(_) => HonourRuntime::WithoutClear,
		};
		Some(Self { rpc, layout, runtime, point_freeze: u64::try_from(point_freeze).ok()? })
	}

	/// The chain's time, in seconds since the Unix epoch, which the pallet
	/// compares freezes and call validity against.
	pub async fn now(&self) -> Result<u64, StatementAllowanceError> {
		slot::read_chain_now_seconds(self.rpc).await
	}

	/// What each point alias of `aliases` stores at the best block, in their
	/// order, in one request.
	pub async fn points(
		&self,
		aliases: &[[u8; 32]],
	) -> Result<Vec<Option<PointInfo>>, StatementAllowanceError> {
		let keys = aliases.iter().map(points_key).collect::<Vec<_>>();
		let values = self.rpc.get_storage_many(&keys).await?;
		values
			.into_iter()
			.map(|value| value.map(|bytes| decode_point(self.layout, &bytes)).transpose())
			.collect()
	}
}

fn points_key(alias: &[u8; 32]) -> Vec<u8> {
	[twox_128(PALLET.as_bytes()).as_slice(), &twox_128(b"Points"), &blake2_128(alias), alias]
		.concat()
}

fn decode_point(layout: PointsLayout, bytes: &[u8]) -> Result<PointInfo, StatementAllowanceError> {
	let point = match layout {
		PointsLayout::Struct => StoredVote::decode(&mut &bytes[..]).map(PointInfo::from),
		PointsLayout::Enum => StoredPoint::decode(&mut &bytes[..]).map(|point| match point {
			StoredPoint::Active(vote) => vote.into(),
			StoredPoint::Cleared { cleared_at } => PointInfo::Cleared { cleared_at },
		}),
	};
	Ok(point.map_err(ChainStateError::HonourPointDecode)?)
}

/// `Honour.bestow` arguments.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct BestowCallArgs {
	vote: VoteData,
	call_valid_from: u64,
}

/// The pallet's `VoteData`.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
struct VoteData {
	subject: [u8; 32],
	point: u8,
	direction: PalletDirection,
}

impl BestowCallArgs {
	/// A vote with `point` in `direction` on `subject`, valid from chain time
	/// `call_valid_from`.
	pub fn new(
		subject: [u8; 32],
		point: u8,
		direction: HonourDirection,
		call_valid_from: u64,
	) -> Self {
		Self { vote: VoteData { subject, point, direction: direction.into() }, call_valid_from }
	}

	/// The call's pallet and name.
	pub const CALL: (&'static str, &'static str) = (PALLET, "bestow");
}

/// `Honour.clear` arguments.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct ClearCallArgs {
	point: u8,
	call_valid_from: u64,
}

impl ClearCallArgs {
	/// A clear of `point`, valid from chain time `call_valid_from`.
	pub fn new(point: u8, call_valid_from: u64) -> Self {
		Self { point, call_valid_from }
	}

	/// The call's pallet and name.
	pub const CALL: (&'static str, &'static str) = (PALLET, "clear");
}

/// The pallet's `VoterAuthData`.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct VoterAuthData {
	proof: Vec<u8>,
	ring_index: u32,
	revision: u32,
}

/// The `HonourAuth` extension: one proof that the user is in `ring`, over
/// `contexts` and the extrinsic's implication. A vote proves over its
/// subject and point contexts, in that order, and a clear over its point
/// context.
pub struct HonourAuthExtension<'a> {
	/// Holds the personhood keys.
	pub signer: &'a dyn PersonhoodSigner,
	/// The full-personhood ring the proof is built in.
	pub ring: &'a RingParams,
	/// The ring root revision the proof is built against.
	pub revision: u32,
	/// The contexts the pallet derives the call's aliases in.
	pub contexts: &'a [[u8; 32]],
}

impl TransactionExtension for HonourAuthExtension<'_> {
	type Implicit = ();
	type Explicit = Option<VoterAuthData>;

	fn name(&self) -> &str {
		"HonourAuth"
	}

	fn implicit(&self) {}

	fn explicit(
		&self,
		implication: &InheritedImplication,
	) -> Result<Option<VoterAuthData>, ExtensionError> {
		let proof = self
			.signer
			.prove_multi_context(self.ring, self.contexts, &implication.hash())
			.map_err(ExtensionError::new)?;
		Ok(Some(VoterAuthData { proof, ring_index: self.ring.ring_index, revision: self.revision }))
	}
}

#[cfg(test)]
mod tests;
