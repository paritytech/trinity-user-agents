//! dotNS protocol-registry view helpers shared by the gateway and the
//! runtime's manifest readers.

use alloy_primitives::B256;
use alloy_sol_types::SolCall;

use crate::{
	chain::EvmContractError,
	host_logic::dotns_gateway::{
		DotnsCallError, DotnsError, DotnsPopController, DotnsTransport, ProtocolRegistry,
		discover_pop_controller, namehash_under,
	},
	platform::is_dns_label,
};

/// Runs a contract view and decodes its return data, retaining which stage failed.
pub async fn read_view<T: DotnsTransport + ?Sized, Call: SolCall>(
	transport: &mut T,
	dest: &[u8; 20],
	call: Call,
) -> Result<Call::Return, DotnsCallError> {
	decode_view::<Call>(transport.view(dest, call.abi_encode()).await)
}

/// Decodes a completed contract view.
///
/// Retains transport and contract failures as [`DotnsCallError::View`], and
/// invalid ABI return data as [`DotnsCallError::Decode`].
pub fn decode_view<Call: SolCall>(
	output: Result<Vec<u8>, EvmContractError>,
) -> Result<Call::Return, DotnsCallError> {
	Ok(Call::abi_decode_returns_validate(&output?)?)
}

/// Resolves the deployment's protocol registry.
///
/// Returns `None` when no dispatcher is configured. Discovery and contract-view
/// failures return errors.
pub async fn protocol_registry<T: DotnsTransport + ?Sized>(
	transport: &mut T,
) -> Result<Option<[u8; 20]>, DotnsError> {
	let Some(controller) = discover_pop_controller(transport).await? else {
		tracing::warn!("DotnsGateway.DispatcherAddress is unset, so no dotNS records resolve");
		return Ok(None);
	};
	read_view(transport, &controller, DotnsPopController::protocolRegistryCall {})
		.await
		.map(|registry| Some(registry.into_array()))
		.map_err(DotnsError::ProtocolRegistry)
}

/// One component address out of the protocol registry's address book, so a
/// rotated implementation is picked up without a change here.
pub async fn protocol_component<T: DotnsTransport + ?Sized>(
	transport: &mut T,
	protocol_registry: &[u8; 20],
	name: &str,
) -> Result<[u8; 20], DotnsError> {
	read_view(
		transport,
		protocol_registry,
		ProtocolRegistry::getCall { key: B256::right_padding_from(name.as_bytes()) },
	)
	.await
	.map(|address| address.into_array())
	.map_err(|source| DotnsError::ProtocolComponent { name: name.to_string(), source })
}

/// Whether the deployment declares dotNS release `minimum` or a later one, per
/// `ProtocolRegistry.protocolVersion()`.
///
/// An empty declaration, or one that does not parse as `major.minor.patch`,
/// counts as an earlier release. A pre-release suffix (`2.0.1-rc.1`) counts as
/// its release. A failed read is an error, so an unreachable node is never
/// read as an older release.
pub async fn declares_release_at_least<T: DotnsTransport + ?Sized>(
	transport: &mut T,
	protocol_registry: &[u8; 20],
	minimum: [u64; 3],
) -> Result<bool, DotnsError> {
	let declared = read_view(transport, protocol_registry, ProtocolRegistry::protocolVersionCall {})
		.await
		.map_err(DotnsError::ProtocolVersion)?;
	let release = declared.split_once('-').map_or(declared.as_str(), |(release, _)| release);
	let parts: Option<Vec<u64>> = release.split('.').map(|part| part.parse().ok()).collect();
	Ok(parts.is_some_and(|parts| parts.len() == 3 && parts.as_slice() >= minimum.as_slice()))
}

/// The network TLD with its leading dot (`.paseo`), read from `ProtocolRegistry.tld()`.
///
/// Returns the same errors as [`network_tld_from_view`].
pub async fn network_tld<T: DotnsTransport + ?Sized>(
	transport: &mut T,
	protocol_registry: &[u8; 20],
) -> Result<String, DotnsError> {
	let output = transport
		.view(protocol_registry, ProtocolRegistry::tldCall {}.abi_encode())
		.await;
	network_tld_from_view(output)
}

/// Decodes a completed `ProtocolRegistry.tld()` view.
///
/// Returns [`DotnsError::Tld`] when [`decode_view`] fails, and
/// [`DotnsError::InvalidTld`] when the TLD is not a dot followed by a label that
/// [`is_dns_label`] accepts. A wrong TLD would drop every label carrying the real one.
pub fn network_tld_from_view(
	output: Result<Vec<u8>, EvmContractError>,
) -> Result<String, DotnsError> {
	let tld = decode_view::<ProtocolRegistry::tldCall>(output).map_err(DotnsError::Tld)?;
	if !tld.strip_prefix('.').is_some_and(is_dns_label) {
		return Err(DotnsError::InvalidTld { tld });
	}
	Ok(tld)
}

/// The node of the network TLD: `namehash(tld)` for a single-label TLD.
pub fn tld_node(tld: &str) -> [u8; 32] {
	namehash_under(&[0u8; 32], tld.trim_start_matches('.'))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
