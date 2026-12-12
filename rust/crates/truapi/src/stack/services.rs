//! What a host's own features use from its stack, such as its chains, the
//! DUB and the dotNS contracts.

use trinity_stack::{Coinage, Descriptor};
use truapi::Bytes20;
#[cfg(not(target_arch = "wasm32"))]
use truapi::latest::ChainIdentifier;

#[cfg(not(target_arch = "wasm32"))]
use super::{StackError, held::HeldCopy};
use super::{host_chain::HostChain, payment_asset::PaymentAsset};

/// The chains, services and contracts a host's own features use for one
/// launch.
///
/// They serve features such as a wallet's chains, sign-in through the DUB
/// and dotNS resolution, and come from the copy of the descriptor the host
/// starts from. When the build ships a copy, what the starting copy lacks
/// comes from the bundled one: the DUB together with its TURN issuer, the
/// dotNS content resolver together with its registry, and the IPFS gateway
/// and Coinage each on their own. The chains, the HOP nodes, the payment
/// asset and the `AccountDataStore` contract come from the starting copy
/// alone. A service is the base URL its descriptor prefers.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct StackServices {
	/// The stack's chains, in the descriptor's order.
	pub chains: Vec<HostChain>,
	/// The URLs of the HOP nodes the stack lists, as its `hop` service writes
	/// them. Empty when it lists none.
	pub hop_nodes: Vec<String>,
	/// The Device Uniqueness Backend, which usernames and sign-in go through.
	pub dub: String,
	/// The issuer of the short-lived TURN credentials calls use. It takes the
	/// DUB's tokens, so it comes from the same copy of the descriptor as
	/// [`Self::dub`].
	pub turn: String,
	/// The IPFS gateway, which serves content at `${url}${cid}`.
	pub ipfs_gateway: String,
	/// The dotNS resolver for any name the registry gives no resolver for.
	pub dotns_content_resolver: Bytes20,
	/// The dotNS registry on Asset Hub, which names the resolver of a name,
	/// from the same copy as [`Self::dotns_content_resolver`]. `None` leaves
	/// every name on the content resolver.
	pub dotns_registry: Option<Bytes20>,
	/// The `AccountDataStore` contract on Asset Hub, `None` when the copy the
	/// host starts from names none or the all-zero address, which no contract
	/// has.
	pub account_data_store: Option<Bytes20>,
	/// The instance of the Coinage pallet.
	pub coinage_instance: u32,
	/// The asset the stack pays in, paid in on the chain that runs Coinage.
	/// `None` when the starting copy names none, names it on the chain that
	/// runs Coinage, which [`PaymentAsset`] does not describe, or lacks one of
	/// the two chains or the issuing chain's para id.
	pub payment_asset: Option<PaymentAsset>,
}

/// What a copy of a descriptor gives of [`StackServices`], on its own or
/// [filled](Self::filled_from) from the bundled copy. The `AccountDataStore`
/// contract is not among them, as [`Stack`](super::Stack) holds it.
///
/// A service is the base URL the copy prefers. A service or contract is `None`
/// when the copy it is taken from names none.
#[derive(Clone, PartialEq)]
pub struct NamedServices {
	dub: Option<String>,
	turn: Option<String>,
	ipfs_gateway: Option<String>,
	dotns_registry: Option<Bytes20>,
	dotns_content_resolver: Option<Bytes20>,
	coinage: Option<Coinage>,
}

impl NamedServices {
	/// The DUB's base URL, or `None` when the copy names none.
	pub fn dub(&self) -> Option<&str> {
		self.dub.as_deref()
	}

	/// These, with what they lack taken from `bundled` as [`StackServices`]
	/// says.
	pub fn filled_from(&self, bundled: &Self) -> Self {
		let dub_with_turn = if self.dub.is_some() && self.turn.is_some() { self } else { bundled };
		let dotns = if self.dotns_content_resolver.is_some() { self } else { bundled };
		Self {
			dub: dub_with_turn.dub.clone(),
			turn: dub_with_turn.turn.clone(),
			ipfs_gateway: self.ipfs_gateway.clone().or_else(|| bundled.ipfs_gateway.clone()),
			dotns_registry: dotns.dotns_registry,
			dotns_content_resolver: dotns.dotns_content_resolver,
			coinage: self.coinage.clone().or_else(|| bundled.coinage.clone()),
		}
	}
}

#[cfg(not(target_arch = "wasm32"))]
impl StackServices {
	/// The genesis hash of the stack's People chain, or `None` when the stack
	/// names none.
	pub fn people_genesis(&self) -> Option<[u8; 32]> {
		let people: &str = ChainIdentifier::People.into();
		self.chains
			.iter()
			.find(|chain| chain.role == people)
			.map(|chain| chain.genesis_hash)
	}
}

/// The services a host launches with from `copy`, whose services are already
/// filled from the bundled copy when the build ships one.
///
/// Fails with [`StackError::MissingService`] naming one that is still
/// missing.
#[cfg(not(target_arch = "wasm32"))]
impl TryFrom<&HeldCopy> for StackServices {
	type Error = StackError;

	fn try_from(copy: &HeldCopy) -> Result<Self, Self::Error> {
		let services = &copy.services;
		let missing = |service| StackError::MissingService { service };
		let (dub, turn) = (services.dub.clone().zip(services.turn.clone()))
			.ok_or(missing("dub service together with a turn service"))?;
		let coinage = services.coinage.as_ref().ok_or(missing("coinage instance"))?;
		let chains = copy.host_chains();
		let payment_asset =
			PaymentAsset::of_stack(copy.stack.id(), &copy.descriptor, &chains, &coinage.chain);
		Ok(Self {
			chains,
			hop_nodes: copy.stack.hop_nodes().to_vec(),
			dub,
			turn,
			ipfs_gateway: services.ipfs_gateway.clone().ok_or(missing("ipfs-gateway service"))?,
			dotns_content_resolver: services
				.dotns_content_resolver
				.ok_or(missing("dotns contentResolver"))?,
			dotns_registry: services.dotns_registry,
			account_data_store: copy.stack.account_data_store(),
			coinage_instance: coinage.instance,
			payment_asset,
		})
	}
}

impl From<&Descriptor> for NamedServices {
	fn from(descriptor: &Descriptor) -> Self {
		let preferred = |kind| descriptor.service(kind)?.urls.first().cloned();
		Self {
			dub: preferred("dub"),
			turn: preferred("turn"),
			ipfs_gateway: preferred("ipfs-gateway"),
			dotns_registry: descriptor.dotns_address("registry"),
			dotns_content_resolver: descriptor.dotns_address("contentResolver"),
			coinage: descriptor.coinage.clone(),
		}
	}
}

#[cfg(test)]
mod tests;
