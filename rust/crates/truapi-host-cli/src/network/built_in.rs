//! The built-in networks: each stack's link and the copy of its descriptor
//! this build ships, which the core starts from until it holds a newer one.

use std::{collections::HashMap, sync::LazyLock};

use anyhow::{Result, bail};
use clap::ValueEnum;
use trinity_stack::{Descriptor, Pointer};
use truapi::platform::ReservedValuesPolicy;

use super::{
	Network,
	stack::{LightSpecs, unrunnable},
};
use crate::stack_descriptor::pointer_of;

/// A known stack this build ships a signed copy of, so a command starts
/// without the published descriptor when it is unreachable.
/// `scripts/update-stacks.sh` refreshes `stacks/<name>.json`.
struct BuiltInStack {
	name: &'static str,
	bundle: &'static [u8],
}

impl BuiltInStack {
	fn pointer(&self) -> Pointer {
		trinity_stack::known_stack(self.name).expect("built-in stack is not a known stack")
	}

	fn open_bundled(&self) -> Descriptor {
		trinity_stack::open(self.bundle, &self.pointer())
			.expect("invalid bundled stack")
			.descriptor
	}
}

const PASEO_NEXT_V2_STACK: BuiltInStack = BuiltInStack {
	name: "paseo-next-v2",
	bundle: include_bytes!("../../../../../stacks/paseo-next-v2.json"),
};

const PREVIEWNET_STACK: BuiltInStack = BuiltInStack {
	name: "previewnet",
	bundle: include_bytes!("../../../../../stacks/previewnet.json"),
};

const PCF_DEVNET_STACK: BuiltInStack = BuiltInStack {
	name: "pcf-devnet",
	bundle: include_bytes!("../../../../../stacks/pcf-devnet.json"),
};

/// Real Polkadot's descriptor, signed by PCF. Not a network the CLI runs on:
/// it lists Polkadot's chains and the RPC nodes that tell a fork of Polkadot
/// from Polkadot itself. Only the bundled copy is read;
/// `scripts/update-stacks.sh` refreshes it with the built-ins.
const POLKADOT_REFERENCE_STACK: BuiltInStack = BuiltInStack {
	name: "polkadot",
	bundle: include_bytes!("../../../../../stacks/polkadot.json"),
};

/// The bundled copy of real Polkadot's descriptor, opened once per process.
pub fn polkadot_reference() -> &'static Descriptor {
	static REFERENCE: LazyLock<Descriptor> =
		LazyLock::new(|| POLKADOT_REFERENCE_STACK.open_bundled());
	&REFERENCE
}

/// The key of the built-in stack published at `stack`, when `stack` is that URL with no key of
/// its own. A built-in stack named by its bare URL is then verified, and is the same stack as
/// under its network name.
pub fn built_in_key(stack: &str) -> Option<String> {
	let unsigned = pointer_of(stack, None)
		.ok()
		.flatten()
		.filter(|pointer| pointer.key().is_none())?;
	Network::value_variants().iter().find_map(|network| {
		let built_in = network.built_in_stack().pointer();
		let published = Pointer::new(built_in.url().as_str(), None).ok()?;
		let key = built_in.key().filter(|_| published.same_stack(&unsigned))?;
		Some(format!("0x{}", hex::encode(key)))
	})
}

/// Fails when `descriptor`, fetched from `pointer`, is a built-in network's
/// stack the CLI cannot run on over either chain backend, so a bundled copy
/// cannot start every command with an error.
pub fn ensure_built_in_runnable(pointer: &Pointer, descriptor: &Descriptor) -> Result<()> {
	if Network::of_stack(&pointer.stack_id()).is_none() {
		return Ok(());
	}
	match unrunnable(descriptor, LightSpecs::Required) {
		Some(reason) => {
			bail!("{} is a built-in network's stack the CLI cannot run: {reason}", pointer.url())
		},
		None => Ok(()),
	}
}

/// The light spec with `sha256`, as a descriptor writes it, when a built-in
/// network's bundled copy names it, so the light client starts without the
/// spec's server.
pub fn bundled_light_spec(sha256: &str) -> Option<&'static str> {
	static SPECS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
		Network::value_variants()
			.iter()
			.flat_map(|network| {
				serde_json::from_slice::<HashMap<String, String>>(network.bundled_light_specs())
					.expect("invalid bundled light specs")
			})
			.collect()
	});
	SPECS.get(sha256).map(String::as_str)
}

impl Network {
	fn built_in_stack(self) -> BuiltInStack {
		match self {
			Self::PaseoNextV2 => PASEO_NEXT_V2_STACK,
			Self::Previewnet => PREVIEWNET_STACK,
			Self::PcfDevnet => PCF_DEVNET_STACK,
		}
	}

	/// The light specs the bundled copy names, by `sha256`, as `stack bundle
	/// --light-specs` writes them. `scripts/update-stacks.sh` refreshes them
	/// with the copy.
	fn bundled_light_specs(self) -> &'static [u8] {
		match self {
			Self::PaseoNextV2 => {
				include_bytes!("../../../../../stacks/light-specs/paseo-next-v2.json")
			},
			Self::Previewnet => include_bytes!("../../../../../stacks/light-specs/previewnet.json"),
			Self::PcfDevnet => include_bytes!("../../../../../stacks/light-specs/pcf-devnet.json"),
		}
	}

	/// The network's name, such as `previewnet`, which its state directory
	/// takes.
	pub fn name(self) -> &'static str {
		self.built_in_stack().name
	}

	/// The pointer of the network's stack, with the key it is signed with.
	pub fn pointer(self) -> Pointer {
		self.built_in_stack().pointer()
	}

	/// The signed copy of the network's descriptor this build ships.
	pub fn bundle(self) -> &'static [u8] {
		self.built_in_stack().bundle
	}

	/// The network's policy on reserved values.
	///
	/// Set as a host build sets it for each stack it ships: allowed only on
	/// pcf-devnet, which runs on `dot`. The core pins a stack allowed them to
	/// its bundled copy, so a testnet allowed them would no longer follow a
	/// wipe.
	pub fn reserved_values(self) -> ReservedValuesPolicy {
		match self {
			Self::PcfDevnet => ReservedValuesPolicy::ALLOWED,
			Self::PaseoNextV2 | Self::Previewnet => ReservedValuesPolicy::default(),
		}
	}

	/// The built-in network whose stack has `stack_id`, or `None` for any
	/// other stack.
	pub fn of_stack(stack_id: &str) -> Option<Self> {
		Self::value_variants()
			.iter()
			.copied()
			.find(|network| network.pointer().stack_id() == stack_id)
	}

	/// The bundled copy of this network's stack, connected to over
	/// `chain_backend`, without fetching or storing anything.
	#[cfg(test)]
	pub fn bundled_stack(self, chain_backend: crate::chain::ChainBackend) -> super::Stack {
		let access = super::testing::test_access(chain_backend);
		let descriptor = self.built_in_stack().open_bundled();
		super::testing::stack_on(&self.pointer().stack_id(), descriptor, &access)
			.expect("invalid bundled stack")
	}

	/// The stack that an app bundling this network's copy opens through the
	/// network's link.
	#[cfg(test)]
	pub fn app_stack(self) -> truapi::platform::Stack {
		truapi::platform::Stack::bundled(&self.pointer(), self.bundle(), &self.reserved_values())
			.expect("invalid bundled stack")
	}
}

#[cfg(test)]
mod tests;
