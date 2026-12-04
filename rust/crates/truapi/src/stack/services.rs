//! What a host's own features use from its stack, such as the DUB and the
//! dotNS contracts.

use trinity_stack::Descriptor;
use truapi::Bytes20;

use super::account_data_store_in;

/// The services and contracts of a stack that a host's own features use, as
/// its descriptor names them.
///
/// Each service lists its base URLs, most preferred first, and is empty when
/// the stack names none. A contract or the Coinage instance is `None` when the
/// stack names none.
#[cfg_attr(test, derive(Debug, PartialEq))]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct StackServices {
	/// The Device Uniqueness Backend, which usernames and sign-in go through.
	pub dub: Vec<String>,
	/// The issuer of the short-lived TURN credentials calls use.
	pub turn: Vec<String>,
	/// The IPFS gateway, which serves content at `${url}${cid}`.
	pub ipfs_gateway: Vec<String>,
	/// The dotNS registry on Asset Hub, which names the resolver of a name.
	pub dotns_registry: Option<Bytes20>,
	/// The dotNS resolver for a name the registry names none for.
	pub dotns_content_resolver: Option<Bytes20>,
	/// The `AccountDataStore` contract on Asset Hub, `None` also when the stack
	/// names the all-zero address, which no contract has.
	pub account_data_store: Option<Bytes20>,
	/// The instance of the Coinage pallet.
	pub coinage_instance: Option<u32>,
}

impl From<&Descriptor> for StackServices {
	fn from(descriptor: &Descriptor) -> Self {
		let urls =
			|kind| descriptor.service(kind).map(|service| service.urls.clone()).unwrap_or_default();
		Self {
			dub: urls("dub"),
			turn: urls("turn"),
			ipfs_gateway: urls("ipfs-gateway"),
			dotns_registry: descriptor.dotns_address("registry"),
			dotns_content_resolver: descriptor.dotns_address("contentResolver"),
			account_data_store: account_data_store_in(descriptor),
			coinage_instance: descriptor.coinage.as_ref().map(|coinage| coinage.instance),
		}
	}
}
