//! The Trinity stack a host runs, read from its descriptor.
//!
//! The core takes all of its chain configuration from the stack.
//! [`StackRefresh::load`] starts a stack its build bundles, checked against the
//! key in its link, when the link carries one, and the build's
//! [`ReservedValuesPolicy`].
//! [`StackRefresh::import`] starts one the build ships no copy of, for a tool.
//! For a stack a person picks from a link, a host calls
//! [`BuildConfig::import`] once and [`BuildConfig::open_imported`] on each
//! start. Each start keeps the descriptor current while the core runs, and
//! refuses a copy that changes a field the first copy pins: the TLD on every
//! stack, and more on a stack the policy allows reserved values. A runtime
//! built on the resulting [`Stack`] checks the genesis hash of each chain it
//! connects to and, on a signing host, People's `NetworkSuffix`. The refresh
//! can also check that the DUB's attester holds attestations on People, and a
//! native host runs that check before a username claim. The refresh reports
//! what differs from the descriptor.

#[cfg(not(target_arch = "wasm32"))]
mod address_prefix;
mod build_config;
#[cfg(not(target_arch = "wasm32"))]
mod bundled_chain_facts;
#[cfg(not(target_arch = "wasm32"))]
mod chain_facts;
#[cfg(not(target_arch = "wasm32"))]
mod chain_property;
#[cfg(not(target_arch = "wasm32"))]
mod chain_property_reads;
#[cfg(not(target_arch = "wasm32"))]
mod claim_check;
mod dub_attester;
mod fetcher;
#[cfg(test)]
mod fixtures;
mod held;
mod host_chain;
mod import;
#[cfg(not(target_arch = "wasm32"))]
mod native_token;
mod payment_asset;
#[cfg(not(target_arch = "wasm32"))]
mod payment_asset_reads;
mod pinned;
mod records;
mod refresh;
mod services;
mod source;
mod storage_name;

use parity_scale_codec::{Decode, Encode};
use trinity_stack::{Chain, Descriptor, Pointer, open};
use truapi::latest::{
	ChainIdentifier, RemoteChainInfoError, RemoteChainInfoRequest, RemoteChainInfoResponse,
};

use crate::{
	CallError, ProductId, display_text::sanitize_for_display, dotns_name::is_dns_label,
	product_id::PRODUCT_SHARE_SUFFIX,
};

pub use build_config::{AppIds, BuildConfig, BuildConfigError};
#[cfg(not(target_arch = "wasm32"))]
pub use bundled_chain_facts::{BundledChainFacts, ChainFactsReadError};
#[cfg(not(target_arch = "wasm32"))]
pub use chain_facts::{ChainFacts, HeldAsset, Token};
#[cfg(not(target_arch = "wasm32"))]
pub use chain_property_reads::ChainPropertyReads;
#[cfg(not(target_arch = "wasm32"))]
pub use claim_check::{DubCheckError, check_dub_for_claim};
pub use dub_attester::PeopleStorage;
pub use fetcher::StackFetcher;
pub use host_chain::{HostChain, StaleChainCaches, stale_chain_caches};
pub use import::{StackImport, StackImportError, StackImportPrompt};
pub use payment_asset::{KeptAsset, PaymentAsset};
#[cfg(all(test, not(target_arch = "wasm32")))]
pub use payment_asset_reads::AssetLocation;
#[cfg(not(target_arch = "wasm32"))]
pub use payment_asset_reads::{PaymentAssetChains, PaymentAssetReads};
pub use pinned::Pinned;
pub use records::{CoreStorageRecords, ReplaceCheck, StackRecords};
pub use refresh::{StackChecks, StackHost, StackRefresh};
pub use services::StackServices;
pub use source::{
	StackAnswerError, StackFetchAnswer, StackFetchRequest, StackFetchResponse, StackMismatch,
	StackRefreshOutcome, StackStatus,
};
pub use storage_name::stack_storage_name;

const POLKADOT_RELAY_GENESIS: [u8; 32] = [
	0x91, 0xb1, 0x71, 0xbb, 0x15, 0x8e, 0x2d, 0x38, 0x48, 0xfa, 0x23, 0xa9, 0xf1, 0xc2, 0x51, 0x82,
	0xfb, 0x8e, 0x20, 0x31, 0x3b, 0x2c, 0x1e, 0xb4, 0x92, 0x19, 0xda, 0x7a, 0x70, 0xce, 0x90, 0xc3,
];

const POLKADOT_ASSET_HUB_GENESIS: [u8; 32] = [
	0x68, 0xd5, 0x6f, 0x15, 0xf8, 0x5d, 0x31, 0x36, 0x97, 0x0e, 0xc1, 0x69, 0x46, 0x04, 0x0b, 0xc1,
	0x75, 0x26, 0x54, 0xe9, 0x06, 0x14, 0x7f, 0x7e, 0x43, 0xe9, 0xd5, 0x39, 0xd7, 0xc3, 0xde, 0x2f,
];

const POLKADOT_PEOPLE_GENESIS: [u8; 32] = [
	0x67, 0xfa, 0x17, 0x7a, 0x09, 0x7b, 0xfa, 0x18, 0xf7, 0x7e, 0xa9, 0x5a, 0xb5, 0x6e, 0x9b, 0xcd,
	0xfe, 0xb0, 0xe5, 0xb8, 0xa4, 0x0e, 0x46, 0x29, 0x8b, 0xb9, 0x3e, 0x16, 0xb6, 0xfc, 0x50, 0x08,
];

const POLKADOT_BULLETIN_GENESIS: [u8; 32] = [
	0x27, 0x61, 0xc9, 0x52, 0x59, 0xd5, 0x9e, 0x55, 0xae, 0x3d, 0xaf, 0x75, 0x6c, 0x14, 0x13, 0xb4,
	0x6e, 0x45, 0xa5, 0xa2, 0x98, 0x72, 0x99, 0xf8, 0xef, 0x8e, 0x5d, 0x8e, 0x47, 0x76, 0xcb, 0xc4,
];

/// Polkadot's Relay, Asset Hub, People and Bulletin genesis hashes, from PCF's
/// signed Polkadot descriptor. A transaction signed for a chain with one of
/// them can also be valid on Polkadot itself.
const RESERVED_GENESIS_HASHES: [[u8; 32]; 4] = [
	POLKADOT_RELAY_GENESIS,
	POLKADOT_ASSET_HUB_GENESIS,
	POLKADOT_PEOPLE_GENESIS,
	POLKADOT_BULLETIN_GENESIS,
];

/// The `contracts` name of the contract each seed registers its installations in.
const ACCOUNT_DATA_STORE_CONTRACT: &str = "accountDataStore";

/// The `services` kind that lists the stack's HOP nodes.
const HOP_SERVICE: &str = "hop";

/// Polkadot's dotNS TLD. The RFC-0022 identities derived under it are a
/// person's Polkadot identities.
const RESERVED_TLD: &str = "dot";

/// The TLD RFC 6761 reserves for the local machine: every name under it
/// resolves there.
const LOOPBACK_TLD: &str = "localhost";

/// An id the stack serves no product under.
#[derive(Debug, Clone, PartialEq, Eq, derive_more::Error)]
pub struct UnservedProduct {
	/// The id that was named.
	pub product_id: ProductId,
	/// The stack's own TLD.
	pub stack_tld: String,
	/// The id the stack serves the named product under, when the id is a
	/// name it reads as one of its own: a `dot` name on a stack with another
	/// TLD.
	pub served_as: Option<ProductId>,
}

impl core::fmt::Display for UnservedProduct {
	fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		let Self { product_id, stack_tld, served_as } = self;
		write!(formatter, "the {stack_tld} stack serves no product under the id {product_id}")?;
		match served_as {
			Some(served) => write!(formatter, ", which names its product {served}"),
			None => Ok(()),
		}
	}
}

/// A request naming such a product is malformed, the same as one whose id
/// does not parse.
impl<D> From<UnservedProduct> for CallError<D> {
	fn from(error: UnservedProduct) -> Self {
		CallError::MalformedFrame { reason: error.to_string() }
	}
}

/// A host build's policy on reserved values for its stack.
///
/// The core reserves Polkadot's genesis hashes and the `dot` TLD, and a build
/// can reserve more. A stack that names a reserved value starts only with
/// `allowed`. With it, the stack is pinned to its first copy, the bundled one
/// or for an imported stack the first one the core held: a newer copy that
/// changes its chain roles, genesis hashes, `assets`, `contracts`, `dotns` or
/// `coinage` is refused. Any other stack would no longer follow a wipe, so a
/// build sets `allowed` only on a stack that names a reserved value. The core
/// also keeps each chain's `lightSpec` from the bundled copy, or from the
/// copy an imported stack started from, because a light spec decides which
/// chain a light client follows. Every stack also keeps its TLD, and nothing
/// else is pinned. A newer copy can still change the RPC endpoints,
/// `services` and `paraId`, so only reads through a light client are
/// protected, and a host restarts for a service in [`StackServices`]. It can
/// also change `network`, `generation`, `validUntil` and `expiresAt`: a new
/// `network` or `generation` makes the host restart, and a copy past
/// `expiresAt` marks the stack expired. It can change `name` too, which the
/// core only shows.
///
/// The core refuses a policy that would reserve less than it says: `allowed`
/// together with extra values, which the allowed stack may name anyway, and
/// an extra TLD that no stack can have: one that is not a DNS label, or a
/// TLD whose names already mean something else. It refuses the policy before
/// it reads the stack.
///
/// The pins hold for a stack the core resolves with [`StackRefresh::load`],
/// [`StackRefresh::import`] or [`StackRefresh::open_imported`]. A host that builds its stack with
/// [`Stack::new`] and fetches newer copies itself has to refuse such a copy itself.
#[derive(Clone, Default)]
pub struct ReservedValuesPolicy {
	/// Whether the stack may name reserved values. A build that sets it
	/// reserves no extra values, and [`Stack::bundled`] and
	/// [`StackRefresh::load`] refuse its pointer when it carries no key.
	pub allowed: bool,
	/// Genesis hashes reserved on top of the core's.
	pub extra_genesis_hashes: Vec<[u8; 32]>,
	/// dotNS TLDs reserved on top of the core's, each written as a stack's TLD
	/// is, without the leading dot.
	pub extra_tlds: Vec<String>,
}

impl ReservedValuesPolicy {
	/// Allows the stack every reserved value and reserves no extra ones.
	pub const ALLOWED: Self =
		Self { allowed: true, extra_genesis_hashes: Vec::new(), extra_tlds: Vec::new() };

	/// The policy a stack a person imports runs under in a build with this
	/// one: never allowed reserved values, and held to the build's extra
	/// ones. If it ever returns a policy that allows reserved values, the host
	/// import path must also refuse unsigned pointers, as
	/// [`StackRefresh::load`] does.
	#[must_use]
	pub fn for_imports(&self) -> Self {
		Self { allowed: false, ..self.clone() }
	}

	/// Refuses extra values that would reserve nothing: any at all when the
	/// stack is allowed reserved values, and a TLD no stack can have.
	fn refuse_extras_that_reserve_nothing(&self) -> Result<(), StackError> {
		if self.allowed && !(self.extra_genesis_hashes.is_empty() && self.extra_tlds.is_empty()) {
			return Err(StackError::AllowedWithExtras);
		}
		let no_stack_can_have =
			|tld: &&String| !is_dns_label(tld) || taken_tld_reason(tld).is_some();
		match self.extra_tlds.iter().find(no_stack_can_have) {
			Some(tld) => Err(StackError::UnsupportedReservedTld { tld: tld.clone() }),
			None => Ok(()),
		}
	}

	/// Refuses a pointer without a key when the stack is allowed reserved
	/// values. Any other stack may be unsigned.
	fn refuse_unsigned(&self, pointer: &Pointer) -> Result<(), StackError> {
		match (self.allowed, pointer.key()) {
			(true, None) => Err(StackError::Unsigned),
			_ => Ok(()),
		}
	}

	fn refuse_tld(&self, tld: &str) -> Result<(), StackError> {
		if self.allowed {
			return Ok(());
		}
		if tld == RESERVED_TLD || self.extra_tlds.iter().any(|extra| extra == tld) {
			return Err(StackError::ReservedTld { tld: tld.to_owned() });
		}
		Ok(())
	}

	fn refuse_genesis(
		&self,
		genesis_hashes: impl IntoIterator<Item = [u8; 32]>,
	) -> Result<(), StackError> {
		if self.allowed {
			return Ok(());
		}
		let is_reserved = |genesis_hash: &[u8; 32]| {
			RESERVED_GENESIS_HASHES.contains(genesis_hash) ||
				self.extra_genesis_hashes.contains(genesis_hash)
		};
		match genesis_hashes.into_iter().find(is_reserved) {
			Some(genesis_hash) => Err(StackError::ReservedGenesis { genesis_hash }),
			None => Ok(()),
		}
	}
}

/// The stack a host runs: its [`StackIdentity`], the network `get_chain_info`
/// reports, the dotNS TLD, the genesis hash of each chain role the core uses,
/// the Asset Hub contracts the core reads, and the HOP nodes it lists.
///
/// Two stacks are equal when all of these are. The stack a [`StackRefresh`]
/// hands out also carries the checks of its chains, and a stack read through a
/// pointer carries that pointer. Equality ignores both, and the display name.
#[derive(derive_more::Debug, Clone, derive_more::PartialEq, derive_more::Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Object))]
pub struct Stack {
	identity: StackIdentity,
	network: String,
	tld: String,
	chains: StackChains,
	account_data_store: Option<[u8; 20]>,
	hop_nodes: Vec<String>,
	#[partial_eq(skip)]
	name: String,
	#[partial_eq(skip)]
	pointer: Option<Pointer>,
	#[debug(skip)]
	#[partial_eq(skip)]
	checks: Option<StackChecks>,
}

/// A stack's id and the generation of its chains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackIdentity {
	/// An opaque, non-empty string that tells this stack apart from others,
	/// including a fork with its source's genesis hashes.
	///
	/// A stack read from its link takes `trinity_stack::Pointer::stack_id`:
	/// the key in hex, or the URL of a stack without a key. [`Stack::local`]
	/// takes the tool's own id for a local file, and a test host passes any
	/// string.
	pub id: String,
	/// The descriptor's `generation`, which changes whenever the stack
	/// restarts its chains, as after a wipe. Must not be empty.
	pub generation: String,
}

/// One run of a stack's chains, from one wipe to the next: the stack's id, the
/// descriptor's `generation` and the genesis hashes of the chains the core
/// reads. Both the generation and the hashes are compared, so a wipe is
/// noticed when the operator changed either. The relay chain is left out: the
/// core never reads it, so adding or removing it is not a wipe.
#[derive(PartialEq, Encode, Decode)]
pub struct StackRun {
	stack_id: String,
	generation: String,
	asset_hub: [u8; 32],
	people: [u8; 32],
	bulletin: [u8; 32],
}

/// The byte that leads a value [`StackRun::stamp`] wrote, ahead of the run.
/// A value led by another byte, or too short to hold a run after it, reads as
/// stored without a run.
const STAMP_TAG: u8 = 3;

impl StackRun {
	/// `value` led by this run, for a value read from the chains that is
	/// stored. [`Self::read_stamped`] gives it back only in the same run.
	pub fn stamp(&self, value: &[u8]) -> Vec<u8> {
		let mut stamped = vec![STAMP_TAG];
		self.encode_to(&mut stamped);
		stamped.extend_from_slice(value);
		stamped
	}

	/// The value [`Self::stamp`] stored in `stamped` in this run, or `None`
	/// when another run stamped it or nothing did.
	pub fn read_stamped<'a>(&self, stamped: &'a [u8]) -> Option<&'a [u8]> {
		Self::split_stamped(stamped)
			.filter(|(run, _)| run == self)
			.map(|(_, value)| value)
	}

	/// The run that stamped `stamped` and the value it leads, or `None` when
	/// `stamped` carries no stamp.
	pub fn split_stamped(stamped: &[u8]) -> Option<(Self, &[u8])> {
		let mut value = stamped.strip_prefix(&[STAMP_TAG])?;
		Some((Self::decode(&mut value).ok()?, value))
	}

	/// Whether one of the chains of this run has `genesis_hash`.
	fn has_chain(&self, genesis_hash: [u8; 32]) -> bool {
		[self.asset_hub, self.people, self.bulletin].contains(&genesis_hash)
	}

	/// Whether what `earlier` stored about `chain`, one of its chains, is stale
	/// in this run: `earlier` ran another stack, the generation changed, which
	/// restarts every chain, or this run no longer has the chain. A chain
	/// restarted under the same generation leaves what was stored about the
	/// others.
	pub fn lost_since(&self, earlier: &Self, chain: [u8; 32]) -> bool {
		earlier.has_chain(chain) &&
			(earlier.stack_id != self.stack_id ||
				earlier.generation != self.generation ||
				!self.has_chain(chain))
	}
}

/// The genesis hash of each chain role the host serves. Asset Hub, People and
/// Bulletin are required: the core reads dotNS and runs SSO and its own
/// preimage submission over them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackChains {
	/// The relay chain. The core reads nothing from it itself, but reports its
	/// genesis hash through `get_chain_info`, so a new one also asks for a
	/// restart. `None` for a host that serves none, such as the CLI.
	pub relay: Option<[u8; 32]>,
	/// Asset Hub, where the dotNS contracts are deployed. Product manifests and
	/// session usernames resolve from it.
	pub asset_hub: [u8; 32],
	/// The People chain.
	pub people: [u8; 32],
	/// The Bulletin chain.
	pub bulletin: [u8; 32],
}

/// Why a stack was refused.
#[derive(Debug, PartialEq, derive_more::Display, derive_more::Error)]
pub enum StackError {
	/// The pointer is not a stack link.
	#[display("stack pointer is not a stack link: {_0}")]
	Pointer(#[error(not(source))] trinity_stack::Error),
	/// The pointer carries no key, but the stack is allowed reserved values.
	/// The build pins such a stack to its bundled copy, so it must be signed:
	/// only the key ties a copy it fetches later to the publisher of that one.
	#[display("stack pointer has no key; a stack allowed reserved values must be signed")]
	Unsigned,
	/// A stack its build ships no copy of, with no stored copy either, could
	/// not be fetched.
	#[display("stack descriptor could not be fetched: {reason}")]
	Unreachable {
		/// Why the fetch failed: the host's error, or the limit of the core's
		/// that the answer broke.
		reason: String,
	},
	/// The descriptor breaks a rule or does not verify under the pointer's
	/// key.
	#[display("stack descriptor refused ({}): {_0}", _0.code())]
	Descriptor(#[error(not(source))] trinity_stack::Error),
	/// The descriptor has no chain with this role.
	#[display("stack has no {} chain", <&str>::from(*chain))]
	MissingChain {
		/// The missing role.
		chain: ChainIdentifier,
	},
	/// The Relay or Asset Hub genesis hash is all zero, which names no chain.
	/// A stack without a Relay leaves the role out.
	#[display("stack {} chain has an all-zero genesis hash", <&str>::from(*chain))]
	ZeroGenesis {
		/// The role with the all-zero hash.
		chain: ChainIdentifier,
	},
	/// The stack's id or generation is empty.
	#[display("stack {field} is empty")]
	EmptyIdentity {
		/// `id` or `generation`.
		field: &'static str,
	},
	/// The TLD is not a DNS label, so no dotNS name can end in it.
	#[display("stack tld {tld:?} is not a lowercase DNS label")]
	InvalidTld {
		/// The descriptor's TLD.
		tld: String,
	},
	/// The TLD is a DNS label whose names already mean something else: share
	/// hosts end in `.li`, and every name under `localhost` resolves to the
	/// local machine (RFC 6761).
	#[display("stack tld {tld:?} is reserved: {reason}")]
	TakenTld {
		/// The descriptor's TLD.
		tld: String,
		/// What names under it already are.
		reason: &'static str,
	},
	/// The build allows its stack reserved values and also reserves extra
	/// ones, which that stack may then name.
	#[display(
		"reserved values that allow the stack every reserved value cannot reserve extra ones"
	)]
	AllowedWithExtras,
	/// The build reserves a TLD that no stack can have, so it reserves nothing.
	#[display("reserved tld {tld:?} is not a TLD a stack can have")]
	UnsupportedReservedTld {
		/// The entry as the build wrote it.
		tld: String,
	},
	/// The TLD is reserved, and the build does not allow it.
	#[display("stack uses the reserved tld {tld}, which this build does not allow")]
	ReservedTld {
		/// The reserved TLD.
		tld: String,
	},
	/// A chain, under any role, has a reserved genesis hash, and the build
	/// does not allow it.
	#[display(
		"stack uses the reserved genesis hash 0x{}, which this build does not allow",
		hex::encode(genesis_hash)
	)]
	ReservedGenesis {
		/// The reserved genesis hash.
		genesis_hash: [u8; 32],
	},
	/// A stored or fetched copy changes a field the bundled copy pins, or
	/// for a stack its build ships no copy of, the first copy the core held.
	#[display("stack descriptor changes {field}, which its first copy pins")]
	PinnedFieldChanged {
		/// What differs: a top-level field by the name the descriptor gives
		/// it, or a few words for a part of its `chains`.
		field: &'static str,
	},
	/// A link names another stack than the build's own, and the build
	/// config does not accept imported stacks.
	#[display("this build does not accept imported stacks")]
	ImportsNotAccepted,
	/// An imported stack has no stored copy the core can run. A host imports
	/// the stack before it first runs it.
	#[display("the imported stack has no stored copy the core can run; import it first")]
	NotImported,
	/// A stack's record could not be read, or was not read within a few
	/// seconds. For an imported stack the core then cannot tell whether it was
	/// imported.
	#[display("the stack's stored copy could not be read: {reason}")]
	RecordUnreadable {
		/// The store's error, or the wait that passed.
		reason: String,
	},
	/// Neither the starting copy nor the bundled copy names a service or
	/// contract the host needs.
	#[display("stack descriptor names no {service}")]
	MissingService {
		/// What is missing, such as `ipfs-gateway service` or
		/// `coinage instance`.
		service: &'static str,
	},
}

impl Stack {
	/// The stack a host build bundles, read from the bundled copy alone:
	/// `pointer` is the stack's pointer, which must carry a key when
	/// `reserved_values` allows reserved values, `descriptor` the copy the
	/// build ships, and `reserved_values` the build's policy on reserved
	/// values. A host starts through [`StackRefresh::load`] instead, which
	/// also reads the copy the core stored.
	///
	/// Fails with a [`StackError`] naming the rule the policy, the pointer or
	/// the copy breaks, in that order. `validUntil` and `expiresAt` are not
	/// checked.
	pub fn bundled(
		pointer: &Pointer,
		descriptor: &[u8],
		reserved_values: &ReservedValuesPolicy,
	) -> Result<Self, StackError> {
		reserved_values.refuse_extras_that_reserve_nothing()?;
		reserved_values.refuse_unsigned(pointer)?;
		let verified = open(descriptor, pointer).map_err(StackError::Descriptor)?;
		Self::read_through(pointer, &verified.descriptor, reserved_values)
	}

	/// The stack `descriptor` names, read through `pointer`, which gives the
	/// stack its id and is kept as [`Self::pointer`].
	fn read_through(
		pointer: &Pointer,
		descriptor: &Descriptor,
		reserved_values: &ReservedValuesPolicy,
	) -> Result<Self, StackError> {
		let stack = Self::from_descriptor(pointer.stack_id(), descriptor, reserved_values)?;
		Ok(Self { pointer: Some(pointer.clone()), ..stack })
	}

	/// The stack a local descriptor file names, under `stack_id`, the tool's
	/// own id for the file, since a file has no pointer.
	///
	/// Fails with the rule the descriptor or `reserved_values` breaks. Nothing
	/// refreshes the stack, and `validUntil` and `expiresAt` are not checked.
	pub fn local(
		stack_id: String,
		descriptor: &Descriptor,
		reserved_values: &ReservedValuesPolicy,
	) -> Result<Self, StackError> {
		reserved_values.refuse_extras_that_reserve_nothing()?;
		Self::from_descriptor(stack_id, descriptor, reserved_values)
	}

	/// The stack a verified descriptor names, when the core can run it under
	/// `reserved_values`, a policy already checked. Its id is `stack_id` and
	/// its generation the descriptor's. A reserved genesis hash is refused
	/// under any role, including one the core does not read.
	/// `validUntil` and `expiresAt` are not checked.
	fn from_descriptor(
		stack_id: String,
		descriptor: &Descriptor,
		reserved_values: &ReservedValuesPolicy,
	) -> Result<Self, StackError> {
		reserved_values.refuse_genesis(descriptor.chains.iter().map(Chain::genesis))?;
		let genesis_of =
			|chain: ChainIdentifier| descriptor.chain(chain.into()).map(Chain::genesis);
		let required = |chain| genesis_of(chain).ok_or(StackError::MissingChain { chain });
		let chains = StackChains {
			relay: genesis_of(ChainIdentifier::Relay),
			asset_hub: required(ChainIdentifier::AssetHub)?,
			people: required(ChainIdentifier::People)?,
			bulletin: required(ChainIdentifier::Bulletin)?,
		};
		let identity = StackIdentity { id: stack_id, generation: descriptor.generation.clone() };
		let stack = Self::from_chains(
			identity,
			descriptor.network.clone(),
			descriptor.tld.clone(),
			chains,
			reserved_values,
		)?;
		Ok(Self {
			account_data_store: account_data_store_in(descriptor),
			hop_nodes: hop_nodes_in(descriptor),
			name: display_name(&descriptor.name),
			..stack
		})
	}

	/// A stack from genesis hashes a host resolved itself rather than from a
	/// descriptor, such as a test host's. It names no contracts. `hop_nodes`
	/// are the URLs of the HOP nodes the host lists, as a descriptor's `hop`
	/// service writes them; the core refuses product media on any other node,
	/// so with none it refuses all of it.
	///
	/// Applies the same policy, TLD and reserved-value rules as
	/// [`Self::bundled`], and refuses an empty id or generation and an
	/// all-zero Relay or Asset Hub genesis hash.
	pub fn new(
		identity: StackIdentity,
		network: String,
		tld: String,
		chains: StackChains,
		hop_nodes: Vec<String>,
		reserved_values: &ReservedValuesPolicy,
	) -> Result<Self, StackError> {
		reserved_values.refuse_extras_that_reserve_nothing()?;
		let stack = Self::from_chains(identity, network, tld, chains, reserved_values)?;
		Ok(Self { hop_nodes, ..stack })
	}

	/// Checks a stack's identity, TLD and chains under a policy already
	/// checked.
	fn from_chains(
		identity: StackIdentity,
		network: String,
		tld: String,
		chains: StackChains,
		reserved_values: &ReservedValuesPolicy,
	) -> Result<Self, StackError> {
		let fields = [("id", &identity.id), ("generation", &identity.generation)];
		if let Some((field, _)) = fields.into_iter().find(|(_, value)| value.is_empty()) {
			return Err(StackError::EmptyIdentity { field });
		}
		if !is_dns_label(&tld) {
			return Err(StackError::InvalidTld { tld });
		}
		if let Some(reason) = taken_tld_reason(&tld) {
			return Err(StackError::TakenTld { tld, reason });
		}
		let StackChains { relay, asset_hub, people, bulletin } = chains;
		if relay == Some([0; 32]) {
			return Err(StackError::ZeroGenesis { chain: ChainIdentifier::Relay });
		}
		if asset_hub == [0; 32] {
			return Err(StackError::ZeroGenesis { chain: ChainIdentifier::AssetHub });
		}
		reserved_values.refuse_tld(&tld)?;
		reserved_values.refuse_genesis(relay.into_iter().chain([asset_hub, people, bulletin]))?;
		Ok(Self {
			name: display_name(&identity.id),
			identity,
			network,
			tld,
			chains,
			account_data_store: None,
			hop_nodes: Vec::new(),
			pointer: None,
			checks: None,
		})
	}

	/// This stack without its relay chain, for a host that serves none, such
	/// as the CLI. The core then offers products no relay and connects to
	/// none.
	#[must_use]
	pub fn without_relay(self) -> Self {
		Self { chains: StackChains { relay: None, ..self.chains }, ..self }
	}

	/// The stack's identity. See [`StackIdentity::id`].
	pub fn id(&self) -> &str {
		&self.identity.id
	}

	/// The stack's display name, safe to show a person.
	///
	/// The descriptor's `name`, or the stack's id for a stack built from genesis
	/// hashes, as with [`Self::new`]. Control characters, line breaks,
	/// bidirectional overrides and zero width spaces are left out, and the name
	/// is cut to 128 characters. Empty when nothing remains.
	pub fn name(&self) -> &str {
		&self.name
	}

	/// The pointer the stack was read through.
	///
	/// Its link names the stack to another host. `None` for a stack built from a
	/// local file or from genesis hashes, as with [`Self::local`] and
	/// [`Self::new`].
	pub fn pointer(&self) -> Option<&Pointer> {
		self.pointer.as_ref()
	}

	/// The descriptor's `generation`. See [`StackIdentity::generation`].
	pub fn generation(&self) -> &str {
		&self.identity.generation
	}

	/// The run the stack's chains are in.
	pub fn run(&self) -> StackRun {
		let StackChains { asset_hub, people, bulletin, .. } = self.chains;
		let (stack_id, generation) = (self.identity.id.clone(), self.identity.generation.clone());
		StackRun { stack_id, generation, asset_hub, people, bulletin }
	}

	/// The ecosystem `get_chain_info` reports, such as `polkadot` or `paseo`.
	pub fn network(&self) -> &str {
		&self.network
	}

	/// The dotNS TLD without the leading dot. The signing role derives every
	/// reserved RFC-0022 identity under it: `peopl.<tld>` for the identity
	/// account and for the person ring-VRF keys.
	pub fn tld(&self) -> &str {
		&self.tld
	}

	/// The dotNS TLDs a product name can be written under on this stack:
	/// Polkadot's reserved TLD, then its own when it is another one.
	///
	/// Navigation and share hosts recognise a name under either, and
	/// [`Self::served_id`] gives the id the stack serves it under. The free
	/// native functions that take a `network_suffix`, such as
	/// `parse_product_link` and `product_id_matches_network`, judge against
	/// the suffix the host passes instead.
	pub fn accepted_tlds(&self) -> impl Iterator<Item = &str> {
		let own = (self.tld != RESERVED_TLD).then_some(self.tld.as_str());
		[RESERVED_TLD].into_iter().chain(own)
	}

	/// Whether `tld` is one of [`Self::accepted_tlds`].
	pub fn accepts_tld(&self, tld: &str) -> bool {
		self.accepted_tlds().any(|accepted| accepted == tld)
	}

	/// The id this stack serves the product `product_id` names under.
	///
	/// A localhost development id and a name under the stack's own TLD are
	/// ids the stack serves, and come back as they are. On a stack with
	/// another TLD, a name under `dot` is read as the same name under the
	/// stack's TLD, because the stack's own dotNS registry resolves it:
	/// `game.dot` on a `paseo` stack is `game.paseo`. Keys, entropy, storage
	/// and permissions are keyed by the id returned here, so what a stack's
	/// registry publishes never gets the keys of a Polkadot product.
	///
	/// The core reads a name this way where one is written by a product or a
	/// person: a call or a paired host's request that names a product, and a
	/// link. A host does the same with a name it is given, and passes the
	/// core the id it got.
	///
	/// Fails for a name under any other TLD, and for a `dot` name too long to
	/// be an id under the stack's TLD.
	pub fn served_id(&self, product_id: &ProductId) -> Result<ProductId, UnservedProduct> {
		if self.serves(product_id) {
			return Ok(product_id.clone());
		}
		let unserved = || UnservedProduct {
			product_id: product_id.clone(),
			stack_tld: self.tld.clone(),
			served_as: None,
		};
		match product_id.network_suffix() {
			Some(tld) if self.accepts_tld(tld) => {
				product_id.under_tld(&self.tld).map_err(|_| unserved())
			},
			_ => Err(unserved()),
		}
	}

	/// Whether `product_id` is an id this stack serves a product under.
	///
	/// Those are localhost development ids and names under its own TLD. A
	/// `dot` name on a stack with another TLD is not one. It names a product
	/// the stack serves under another id, which [`Self::served_id`] gives.
	pub fn serves(&self, product_id: &ProductId) -> bool {
		product_id.network_suffix().is_none_or(|tld| tld == self.tld)
	}

	/// [`Self::serves`] as a check.
	///
	/// The error carries the id the stack serves the product under when
	/// `product_id` is a name [`Self::served_id`] reads.
	pub fn require_served(&self, product_id: &ProductId) -> Result<(), UnservedProduct> {
		if self.serves(product_id) {
			return Ok(());
		}
		Err(UnservedProduct {
			product_id: product_id.clone(),
			stack_tld: self.tld.clone(),
			served_as: self.served_id(product_id).ok(),
		})
	}

	/// Whether this stack trusts `product_id` as part of the host: a
	/// privileged product under an id it serves. It gets every permission
	/// without a prompt, and first-party standing for consent and the
	/// `Context` manifest scope.
	///
	/// A funding provider the host lists gets remote permissions without a
	/// prompt too, but is not trusted here.
	pub fn trusts(&self, product_id: &ProductId) -> bool {
		self.serves(product_id) && product_id.has_trusted_remote_permissions()
	}

	/// The stack's chains.
	pub fn chains(&self) -> &StackChains {
		&self.chains
	}

	/// The `AccountDataStore` contract on Asset Hub, where each seed registers
	/// its installations. `None` when the descriptor names none, or names the
	/// all-zero address.
	pub fn account_data_store(&self) -> Option<[u8; 20]> {
		self.account_data_store
	}

	/// The URLs of the HOP nodes the stack lists, as its descriptor writes
	/// them. Empty when the descriptor lists no `hop` service, and for a stack
	/// built from parts with none.
	pub fn hop_nodes(&self) -> &[String] {
		&self.hop_nodes
	}

	/// The genesis hash of the chain with this role, or `None` when the stack
	/// has no such chain.
	fn genesis_hash(&self, chain: ChainIdentifier) -> Option<[u8; 32]> {
		let StackChains { relay, asset_hub, people, bulletin } = self.chains;
		match chain {
			ChainIdentifier::Relay => relay,
			ChainIdentifier::AssetHub => Some(asset_hub),
			ChainIdentifier::People => Some(people),
			ChainIdentifier::Bulletin => Some(bulletin),
		}
	}

	/// Answers `get_chain_info` (RFC 0026): the requested chain's genesis hash
	/// and the stack's network, or `NotSupported` when the stack has no such
	/// chain.
	pub fn chain_info(
		&self,
		request: &RemoteChainInfoRequest,
	) -> Result<RemoteChainInfoResponse, RemoteChainInfoError> {
		self.genesis_hash(request.chain)
			.map(|genesis_hash| RemoteChainInfoResponse {
				network: self.network.clone(),
				chain: request.chain,
				genesis_hash,
			})
			.ok_or(RemoteChainInfoError::NotSupported)
	}
}

/// The checks of `stack`'s chains against its descriptor.
///
/// `None` unless a [`StackRefresh`] handed the stack out: the core does not
/// check the chains of a stack built any other way.
pub fn checks(stack: &Stack) -> Option<&StackChecks> {
	stack.checks.as_ref()
}

/// Longest stack name a host shows; the rest is dropped.
const MAX_DISPLAY_NAME_CHARS: usize = 128;

/// `name`, which a stack's publisher chose, as a host shows it to a person.
///
/// Empty when nothing remains once what is unsafe to render is left out.
fn display_name(name: &str) -> String {
	sanitize_for_display(name, MAX_DISPLAY_NAME_CHARS).unwrap_or_default()
}

/// The `AccountDataStore` address `descriptor` names, or `None` when it names
/// none or the all-zero address, which no contract has.
fn account_data_store_in(descriptor: &Descriptor) -> Option<[u8; 20]> {
	descriptor
		.contract_address(ACCOUNT_DATA_STORE_CONTRACT)
		.filter(|address| *address != [0; 20])
}

/// The URLs of the `hop` service `descriptor` lists, or none.
fn hop_nodes_in(descriptor: &Descriptor) -> Vec<String> {
	descriptor
		.service(HOP_SERVICE)
		.map(|service| service.urls.clone())
		.unwrap_or_default()
}

/// What names under `tld` already are, when that rules it out as a stack's
/// TLD.
fn taken_tld_reason(tld: &str) -> Option<&'static str> {
	if PRODUCT_SHARE_SUFFIX.strip_prefix('.') == Some(tld) {
		return Some("share hosts end in .li");
	}
	(tld == LOOPBACK_TLD).then_some("every name under localhost resolves to the local machine")
}

#[cfg(test)]
mod tests;
