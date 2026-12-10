use core::mem;

use super::*;

#[test]
fn a_failed_tld_read_is_an_error() {
	for failure in [
		EvmContractError::Reverted { detail: "tld view absent".into() },
		EvmContractError::Simulation(Box::new(subxt::Error::other_str("offline"))),
		EvmContractError::Dispatch { detail: "0x00".into() },
		EvmContractError::Malformed("invalid SCALE".into()),
	] {
		let expected = failure.to_string();
		let error = network_tld_from_view(Err(failure)).unwrap_err();

		std::assert_matches!(error, DotnsError::Tld(DotnsCallError::View(_)));
		assert_eq!(core::error::Error::source(&error).map(ToString::to_string), Some(expected));
	}
	let result = network_tld_from_view(Ok(vec![0xff]));

	std::assert_matches!(result, Err(DotnsError::Tld(DotnsCallError::Decode(_))), "{result:?}");
}

/// A registry whose `protocolVersion()` answers with `declared`.
struct DeclaredRelease {
	declared: Result<Vec<u8>, EvmContractError>,
}

#[async_trait::async_trait]
impl DotnsTransport for DeclaredRelease {
	async fn storage(&mut self, _key: Vec<u8>) -> Result<Option<Vec<u8>>, DotnsError> {
		panic!("the release is read from the registry")
	}

	async fn view(&mut self, _dest: &[u8; 20], input: Vec<u8>) -> Result<Vec<u8>, EvmContractError> {
		ProtocolRegistry::protocolVersionCall::abi_decode(&input).unwrap();
		mem::replace(&mut self.declared, Ok(Vec::new()))
	}

	async fn views(
		&mut self,
		_dest: &[u8; 20],
		_inputs: Vec<Vec<u8>>,
	) -> Vec<Result<Vec<u8>, EvmContractError>> {
		unreachable!("this lookup uses individual views")
	}
}

fn declares_2_0_1(declared: Result<Vec<u8>, EvmContractError>) -> Result<bool, DotnsError> {
	futures::executor::block_on(declares_release_at_least(
		&mut DeclaredRelease { declared },
		&[0x33; 20],
		[2, 0, 1],
	))
}

#[test]
fn the_declared_release_compares_numerically_and_defaults_to_earlier() {
	let declared = |release: &str| {
		declares_2_0_1(Ok(ProtocolRegistry::protocolVersionCall::abi_encode_returns(
			&release.to_string(),
		)))
		.unwrap()
	};
	let releases = ["2.0.1", "2.0.1-rc.1", "2.1.0", "10.0.0", "1.1.0", "2.0.0", "", "2.0"];
	let outcomes: Vec<bool> = releases.iter().map(|release| declared(release)).collect();

	assert_eq!(outcomes, [true, true, true, true, false, false, false, false]);
}

/// A failed read must not pass for an older release, or a host would skip the
/// checks the newer one needs. Every supported release declares itself.
#[test]
fn a_failed_release_read_is_an_error() {
	for output in [
		Err(EvmContractError::Simulation(Box::new(subxt::Error::other_str("offline")))),
		Err(EvmContractError::Reverted { detail: "no protocolVersion view".into() }),
	] {
		let result = declares_2_0_1(output);

		std::assert_matches!(result, Err(DotnsError::ProtocolVersion(_)), "{result:?}");
	}
}
