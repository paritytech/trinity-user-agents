//! The People chain's `Honour` pallet: its contexts, the points a vote or a
//! clear reads, and the `bestow` and `clear` calls with their `HonourAuth`
//! proof.

use parity_scale_codec::{Decode, DecodeAll};
use scale_info::{Field, PortableRegistry, TypeDef, form::PortableForm};
use sp_crypto_hashing::{blake2_128, twox_128, twox_256};
use subxt::ext::scale_encode::EncodeAsType;
use tracing::warn;
use truapi::latest::HonourDirection;

use crate::{
	chain::{ExtensionError, InheritedImplication, TransactionExtension},
	runtime::statement_allowance::{
		ChainStateError, PersonhoodSigner, StatementAllowanceError, extension::Metadata,
		ring::RingParams, rpc::RpcClient, slot,
	},
};

/// The pallet's name in the runtime metadata.
pub const HONOUR_PALLET: &str = "Honour";
/// The call that casts a vote.
pub const BESTOW_CALL: &str = "bestow";
/// The call that clears a vote.
pub const CLEAR_CALL: &str = "clear";
const POINT_CONTEXT_PREFIX: &[u8] = b"pop:polkadot.network/honour/point:";
const SUBJECT_CONTEXT_PREFIX: &[u8] = b"pop:polkadot.network/honour/subject:";

/// What a used point stores in `Honour.Points`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PointInfo {
	/// The point contains a vote.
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
/// direction through the point of the vote and with `Honour.Points`
/// storing a cleared point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HonourRuntime {
	/// A vote cannot be cleared or change its direction. `Points` stores
	/// every point as a vote struct.
	WithoutClear,
	/// A vote can be cleared or change its direction. `Points` stores an enum
	/// of a vote or a cleared point.
	WithClear,
}

/// What a runtime declares about its `Honour` pallet.
#[derive(Debug, PartialEq, Eq)]
pub struct HonourPallet {
	/// Whether the runtime has `clear`.
	pub runtime: HonourRuntime,
	/// Seconds a used point stays frozen.
	pub point_freeze: u64,
}

impl HonourPallet {
	/// The pallet `metadata` describes, or `None` when the runtime has no
	/// `Honour` pallet. A pallet that lacks an item this host reads, or stores
	/// points in a layout it can't decode, is logged and also returns `None`.
	pub fn read(metadata: &Metadata) -> Option<Self> {
		metadata.call_indices(HONOUR_PALLET, BESTOW_CALL).ok()?;
		let Some(points) = metadata.storage_value_type(HONOUR_PALLET, "Points") else {
			warn!("the People runtime's Honour pallet has no Points storage");
			return None;
		};
		let Some(runtime) = points_layout(metadata.registry(), points) else {
			warn!("the People runtime's Honour.Points has a layout this host cannot read");
			return None;
		};
		let point_freeze = metadata
			.constant_u128(HONOUR_PALLET, "PointFreezeDuration")
			.ok()
			.and_then(|seconds| u64::try_from(seconds).ok());
		let Some(point_freeze) = point_freeze else {
			warn!("the People runtime's Honour pallet has no readable PointFreezeDuration");
			return None;
		};
		Some(Self { runtime, point_freeze })
	}
}

/// The fields of a vote in `Honour.Points`, in the order [`StoredVote`]
/// decodes them.
const VOTE_FIELDS: [&str; 4] = ["subject", "subject_alias", "direction", "last_used_at"];

/// The runtime whose `Honour.Points` values have the type `type_id` of
/// `registry`, or `None` when [`decode_point`] can't read that type.
fn points_layout(registry: &PortableRegistry, type_id: u32) -> Option<HonourRuntime> {
	let has_fields = |fields: &[Field<PortableForm>], expected: &[&str]| {
		fields
			.iter()
			.map(|field| field.name.as_deref())
			.eq(expected.iter().copied().map(Some))
	};
	let is_direction = |type_id: u32| {
		let Some(TypeDef::Variant(direction)) = registry.resolve(type_id).map(|ty| &ty.type_def)
		else {
			return false;
		};
		let variants = direction.variants.iter().map(|variant| (variant.index, variant.name.as_str()));
		variants.eq([(0, "Honourable"), (1, "Dishonourable")])
	};
	let is_vote = |fields: &[Field<PortableForm>]| {
		has_fields(fields, &VOTE_FIELDS) && is_direction(fields[2].ty.id)
	};
	match &registry.resolve(type_id)?.type_def {
		TypeDef::Composite(vote) => is_vote(&vote.fields).then_some(HonourRuntime::WithoutClear),
		TypeDef::Variant(point) => {
			let [active, cleared] = point.variants.as_slice() else {
				return None;
			};
			let readable = (active.index, active.name.as_str()) == (0, "Active") &&
				is_vote(&active.fields) &&
				(cleared.index, cleared.name.as_str()) == (1, "Cleared") &&
				has_fields(&cleared.fields, &["cleared_at"]);
			readable.then_some(HonourRuntime::WithClear)
		},
		_ => None,
	}
}

/// A vote in `Honour.Points`, in the pallet's field order.
#[derive(Decode)]
struct StoredVote {
	subject: [u8; 32],
	subject_alias: [u8; 32],
	direction: PalletDirection,
	last_used_at: u64,
}

/// `Honour.Points` values of a runtime [`HonourRuntime::WithClear`].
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
/// The pallet's `Direction`, in its variant order, which [`points_layout`]
/// checks.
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

/// The `Honour` pallet of one People chain.
pub struct HonourChain<'a> {
	rpc: &'a RpcClient,
	/// What the runtime declares about the pallet.
	pub pallet: HonourPallet,
}

impl<'a> HonourChain<'a> {
	/// The pallet on the chain `metadata` describes, read through `rpc`, as
	/// [`HonourPallet::read`] finds it.
	pub fn new(rpc: &'a RpcClient, metadata: &Metadata) -> Option<Self> {
		HonourPallet::read(metadata).map(|pallet| Self { rpc, pallet })
	}

	/// The chain's time, in seconds since the Unix epoch, which the pallet
	/// compares freezes and call validity against.
	pub async fn read_now(&self) -> Result<u64, StatementAllowanceError> {
		slot::read_chain_now_seconds(self.rpc).await
	}

	/// What each point alias of `aliases` stores at the best block, in their
	/// order, in one request.
	pub async fn read_points(
		&self,
		aliases: &[[u8; 32]],
	) -> Result<Vec<Option<PointInfo>>, StatementAllowanceError> {
		let keys = aliases.iter().map(points_key).collect::<Vec<_>>();
		let values = self.rpc.get_storage_many(&keys).await?;
		values
			.into_iter()
			.map(|value| value.map(|bytes| decode_point(self.pallet.runtime, &bytes)).transpose())
			.collect()
	}
}

fn points_key(alias: &[u8; 32]) -> Vec<u8> {
	[twox_128(HONOUR_PALLET.as_bytes()).as_slice(), &twox_128(b"Points"), &blake2_128(alias), alias]
		.concat()
}

fn decode_point(
	runtime: HonourRuntime,
	bytes: &[u8],
) -> Result<PointInfo, StatementAllowanceError> {
	let point = match runtime {
		HonourRuntime::WithoutClear => StoredVote::decode_all(&mut &bytes[..]).map(PointInfo::from),
		HonourRuntime::WithClear => {
			StoredPoint::decode_all(&mut &bytes[..]).map(|point| match point {
				StoredPoint::Active(vote) => vote.into(),
				StoredPoint::Cleared { cleared_at } => PointInfo::Cleared { cleared_at },
			})
		},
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
	/// Signs with the personhood keys.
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
