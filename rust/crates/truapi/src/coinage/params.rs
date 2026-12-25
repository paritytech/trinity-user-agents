//! A3 · Chain parameters: the per-network configuration, the parameters the
//! layer reads from the runtime, and `validate`, which checks one against the
//! other.
//!
//! No component takes a chain limit from anywhere but [`ChainParams`], so a
//! runtime change can break only this module.

mod constants;
mod limits;
mod origins;

use core::time::Duration;

use subxt::{Metadata, metadata::PalletMetadata, utils::H256};

use self::{
	constants::PalletConstants,
	limits::{PalletLimits, ring_size},
	origins::check_origins,
};
use super::{Exponent, chain};
use crate::{durable::MAX_REBUILD_COOLDOWN, stack::POLKADOT_PEOPLE_GENESIS};

/// The configuration of one network, fixed when the layer is constructed. It
/// names the coinage instance the layer serves and gives every limit the
/// runtime does not publish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainConfig {
	/// The coinage instance the layer serves. The runtime cannot say which of
	/// its instances that is.
	pub instance: u32,
	/// How long a full recycler ring stays usable before it expires.
	pub ring_lifetime: Duration,
	/// How many members one page of a ring holds (B1 invariant 4).
	pub ring_page_size: u32,
	/// How long a period's free tokens stay accepted after the period ends.
	pub token_grace: Duration,
	/// The external asset's minimum balance (F3 invariant 5).
	pub external_minimum_balance: u128,
	/// The time between two blocks, to compare windows with times.
	pub block_time: Duration,
	/// How long before its ring expires an entry is left to the rescue sweep
	/// (F2 invariant 1).
	pub rescue_margin: Duration,
	/// The percentage of the allowance kept as the token reserve (D1
	/// invariant 2).
	pub reserve_share: u8,
	/// The age cutoff when the runtime reports no maximum coin age.
	pub fallback_age_cutoff: u16,
	/// The longest validity window, in blocks, the layer gives a transaction.
	pub longest_window: u32,
	/// The protocol's maximum claim validity window, in blocks.
	pub max_claim_window: u32,
}

const SECONDS_PER_DAY: u64 = 24 * 3600;

/// How long a full recycler ring stays usable on the People chain with
/// `people_genesis`. This is the runtime's `RecyclerExpirationTime`, which it
/// does not publish.
///
/// A network the core does not know counts as a test network. If its rings
/// live shorter, their entries are rescued too late.
fn ring_lifetime(people_genesis: H256) -> Duration {
	let days = if people_genesis.0 == POLKADOT_PEOPLE_GENESIS { 365 } else { 90 };
	Duration::from_secs(days * SECONDS_PER_DAY)
}

impl ChainConfig {
	/// The limits the coinage pallet does not publish, as the shipped
	/// pallet sets them, for `instance` on the People chain with
	/// `people_genesis`.
	pub fn shipped(instance: u32, people_genesis: H256) -> Self {
		Self {
			instance,
			ring_lifetime: ring_lifetime(people_genesis),
			ring_page_size: 255,
			token_grace: Duration::from_secs(3600),
			external_minimum_balance: 1,
			block_time: Duration::from_secs(2),
			rescue_margin: Duration::from_secs(7 * SECONDS_PER_DAY),
			reserve_share: 20,
			fallback_age_cutoff: 14,
			longest_window: 64,
			max_claim_window: 256,
		}
	}
}

/// The part of one coinage instance's record the layer reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceRecord {
	/// The amount of the external asset in one cent.
	pub asset_unit: u128,
}

/// The validated parameters. Only [`validate`] produces a value, so holding
/// one means every check passed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainParams {
	config: ChainConfig,
	limits: PalletLimits,
	age_cutoff: u16,
	instance: InstanceRecord,
}

impl ChainParams {
	/// The configuration the parameters were validated against.
	pub fn config(&self) -> &ChainConfig {
		&self.config
	}

	/// The largest legal exponent. The smallest one the layer uses is 0.
	pub fn largest_exponent(&self) -> Exponent {
		self.limits.largest_exponent
	}

	/// Every legal exponent, smallest first.
	pub fn exponents(&self) -> impl Iterator<Item = Exponent> {
		(0..=self.limits.largest_exponent.get()).filter_map(Exponent::new)
	}

	/// The most coins one split, or one unload's reload, may create.
	pub fn max_split_outputs(&self) -> u32 {
		self.limits.max_split_outputs
	}

	/// The most entries one unload may present.
	pub fn max_unload_entries(&self) -> u32 {
		self.limits.max_unload_entries
	}

	/// The most entries one load from the external asset may create.
	pub fn max_load_entries(&self) -> u32 {
		self.limits.max_load_entries
	}

	/// How many members a recycler ring of any exponent holds.
	pub fn ring_size(&self) -> u32 {
		ring_size(self.limits.ring_exponent)
	}

	/// The exponent `x` of a recycler ring's size class: `2^x − 257`
	/// members, proved in a ring-VRF domain of size `2^(x + 2)`.
	pub fn ring_exponent(&self) -> u8 {
		self.limits.ring_exponent
	}

	/// The coin age from which the layer no longer spends a coin and only
	/// recycles it.
	pub fn age_cutoff(&self) -> u16 {
		self.age_cutoff
	}

	/// The length of one free-token period.
	pub fn token_period(&self) -> Duration {
		self.limits.token_period
	}

	/// The lock after a coin's first failed dispatch; it doubles with each
	/// failure that follows.
	pub fn lock_period(&self) -> Duration {
		self.limits.lock_period
	}

	/// The record of the instance the layer serves.
	pub fn instance(&self) -> &InstanceRecord {
		&self.instance
	}
}

/// The runtime cannot serve the layer, and the check that failed.
#[derive(Clone, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[display("unsupported runtime: {check}")]
pub struct UnsupportedRuntime {
	/// The check that failed.
	pub check: String,
}

impl UnsupportedRuntime {
	fn new(check: impl Into<String>) -> Self {
		Self { check: check.into() }
	}
}

/// Checks the runtime against `config` and returns the parameters the layer
/// runs with.
///
/// `runtime` is the runtime description, `instance` the record of the
/// configured instance (none when the chain has no such instance),
/// `maximum_age` the maximum coin age the runtime reports (none when it
/// reports none, or its read failed), and `extension_version` the extension
/// pipeline the host builds the People chain's transactions with (none when
/// the host maps the chain to no pipeline). Calls and origins are looked up by name
/// (invariant 1); the age cutoff is two below `maximum_age`, or the configured
/// fallback (invariant 2); and the relations of invariant 3 are checked.
pub fn validate(
	runtime: &Metadata,
	instance: Option<&InstanceRecord>,
	maximum_age: Option<u16>,
	extension_version: Option<u8>,
	config: ChainConfig,
) -> Result<ChainParams, UnsupportedRuntime> {
	let pallet = find_pallet(runtime)?;
	check_entry_points(&pallet)?;
	let extension_version = require_extension_version(extension_version)?;
	check_origins(runtime, extension_version)?;
	let constants = PalletConstants::new(runtime, pallet);
	let limits = PalletLimits::read(&constants)?;
	let instance = instance
		.cloned()
		.ok_or_else(|| UnsupportedRuntime::new(format!("no instance {}", config.instance)))?;
	check_configuration(&config, limits.token_period)?;
	let age_cutoff =
		maximum_age.map_or(config.fallback_age_cutoff, |maximum| maximum.saturating_sub(2));
	Ok(ChainParams { config, limits, age_cutoff, instance })
}

fn find_pallet(runtime: &Metadata) -> Result<PalletMetadata<'_>, UnsupportedRuntime> {
	runtime
		.pallet_by_name(chain::PALLET)
		.ok_or_else(|| UnsupportedRuntime::new(format!("no pallet {}", chain::PALLET)))
}

/// Checks that the pallet has every call and view function the layer uses.
fn check_entry_points(pallet: &PalletMetadata<'_>) -> Result<(), UnsupportedRuntime> {
	let has_call = |call: &str| pallet.call_variant_by_name(call).is_some();
	if let Some(missing) = chain::CALLS.into_iter().find(|call| !has_call(call)) {
		return Err(UnsupportedRuntime::new(format!("no call {}::{missing}", chain::PALLET)));
	}
	if pallet.view_function_by_name(chain::FREE_TOKEN_INFO).is_none() {
		let missing = format!("no view function {}::{}", chain::PALLET, chain::FREE_TOKEN_INFO);
		return Err(UnsupportedRuntime::new(missing));
	}
	Ok(())
}

/// The extension pipeline the host maps the People chain to.
fn require_extension_version(mapped: Option<u8>) -> Result<u8, UnsupportedRuntime> {
	mapped.ok_or_else(|| {
		UnsupportedRuntime::new("the host maps the People chain to no extension pipeline")
	})
}

/// The shortest validity window an era can encode, in blocks.
const SHORTEST_WINDOW: u32 = 4;

/// The longest validity window an era encodes exactly, in blocks. A longer one
/// can only start at some block numbers, so a transaction could not start at
/// the block its inputs were read at.
const LONGEST_WINDOW: u32 = 4_096;

/// Checks that an era encodes the longest validity window exactly, and that a
/// claim with it ends within the maximum claim window (invariant 2).
fn check_longest_window(config: &ChainConfig) -> Result<(), UnsupportedRuntime> {
	let window = config.longest_window;
	if !window.is_power_of_two() || !(SHORTEST_WINDOW..=LONGEST_WINDOW).contains(&window) {
		return Err(UnsupportedRuntime::new(format!(
			"the longest validity window is {window} blocks, not a power of two from {SHORTEST_WINDOW} to {LONGEST_WINDOW}"
		)));
	}
	if window > config.max_claim_window {
		let maximum = config.max_claim_window;
		return Err(UnsupportedRuntime::new(format!(
			"the longest validity window is {window} blocks, above the maximum claim window of {maximum}"
		)));
	}
	Ok(())
}

/// The checks on the configuration alone and against the token period
/// (invariants 2 and 3).
fn check_configuration(
	config: &ChainConfig,
	token_period: Duration,
) -> Result<(), UnsupportedRuntime> {
	check_longest_window(config)?;
	let reserve_share = config.reserve_share;
	if reserve_share > 100 {
		let check = format!("the token reserve share is {reserve_share} percent, above 100");
		return Err(UnsupportedRuntime::new(check));
	}
	let longest_wait =
		token_period + config.block_time * config.longest_window + MAX_REBUILD_COOLDOWN;
	let rescue_margin = config.rescue_margin;
	if rescue_margin <= longest_wait {
		return Err(UnsupportedRuntime::new(format!(
			"the rescue margin is {rescue_margin:?}, not above {longest_wait:?}, which is a token period, the longest validity window and the longest rebuild wait"
		)));
	}
	Ok(())
}

#[cfg(test)]
mod tests;
