//! What a host's own features use from its stack, such as the DUB and the
//! dotNS contracts.

use trinity_stack::Descriptor;
use truapi::Bytes20;

use super::account_data_store_in;

/// The services and contracts a host's own features use for one launch.
///
/// They serve features such as sign-in through the DUB and dotNS resolution.
/// A service is the base URL its descriptor prefers.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct StackServices {
	/// The Device Uniqueness Backend, which usernames and sign-in go through.
	pub dub: String,
	/// The issuer of the short-lived TURN credentials calls use. It takes the
	/// DUB's tokens, so it comes from the same copy of the descriptor as
	/// [`Self::dub`].
	pub turn: String,
	/// The IPFS gateway, which serves content at `${url}${cid}`.
	pub ipfs_gateway: String,
	/// The dotNS resolver for a name the registry names none for.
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
}

/// What one copy of a descriptor names of [`StackServices`].
///
/// A service is the base URL the copy prefers. A service or contract is `None`
/// when the copy names none.
#[derive(PartialEq)]
pub struct NamedServices {
	dub: Option<String>,
	turn: Option<String>,
	ipfs_gateway: Option<String>,
	dotns_registry: Option<Bytes20>,
	dotns_content_resolver: Option<Bytes20>,
	account_data_store: Option<Bytes20>,
	coinage_instance: Option<u32>,
}

#[cfg(not(target_arch = "wasm32"))]
impl NamedServices {
	/// The services a host launches with: these, with what they lack taken
	/// from `bundled`.
	///
	/// The DUB comes together with its TURN issuer, and the dotNS content
	/// resolver together with its registry. The IPFS gateway and the Coinage
	/// instance are taken on their own. The `AccountDataStore` contract comes
	/// from these alone. Fails with
	/// [`StackError::MissingService`](super::StackError::MissingService) when
	/// neither names one.
	pub fn for_launch(&self, bundled: &Self) -> Result<StackServices, super::StackError> {
		let missing = |service| super::StackError::MissingService { service };
		let (dub, turn) = self
			.dub_with_turn()
			.or_else(|| bundled.dub_with_turn())
			.ok_or(missing("dub service together with a turn service"))?;
		let ipfs_gateway = self
			.ipfs_gateway
			.as_ref()
			.or(bundled.ipfs_gateway.as_ref())
			.ok_or(missing("ipfs-gateway service"))?;
		let dotns = if self.dotns_content_resolver.is_some() { self } else { bundled };
		let dotns_content_resolver =
			dotns.dotns_content_resolver.ok_or(missing("dotns contentResolver"))?;
		let coinage_instance = self
			.coinage_instance
			.or(bundled.coinage_instance)
			.ok_or(missing("coinage instance"))?;
		Ok(StackServices {
			dub: dub.clone(),
			turn: turn.clone(),
			ipfs_gateway: ipfs_gateway.clone(),
			dotns_content_resolver,
			dotns_registry: dotns.dotns_registry,
			account_data_store: self.account_data_store,
			coinage_instance,
		})
	}

	/// The DUB and the TURN issuer, when this copy names both.
	fn dub_with_turn(&self) -> Option<(&String, &String)> {
		self.dub.as_ref().zip(self.turn.as_ref())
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
			account_data_store: account_data_store_in(descriptor),
			coinage_instance: descriptor.coinage.as_ref().map(|coinage| coinage.instance),
		}
	}
}

#[cfg(test)]
mod tests;
