#[cfg(not(target_arch = "wasm32"))]
mod cache;

#[cfg(not(target_arch = "wasm32"))]
pub use cache::{avatar_record, cached_profiles};

#[cfg(not(target_arch = "wasm32"))]
use futures::StreamExt;

use alloy_primitives::Address;

use base64::{Engine, engine::general_purpose::STANDARD};
use parity_scale_codec::Encode;

use super::*;

use crate::{
	chain::{ContractCall, EvmContractError, MulticallError},
	chain_runtime::RuntimeFailure,
	host_logic::dotns_gateway::{
		DotnsCallError, DotnsPopController, DotnsRegistry, dispatcher_address_key,
	},
	multicall_client::{Call3, CallResult, aggregate3Call},
};

#[cfg(not(target_arch = "wasm32"))]
use crate::{
	Spawner,
	platform::HostInfo,
	runtime::services::RuntimeServices,
	test_support::{StubPlatform, test_stack},
};

const MULTICALL_ADDRESS: [u8; 20] = [0x99; 20];

/// The Multicall3 contract of a test: it decodes a multicall request into its
/// calls and encodes their results. The fake that holds it runs the calls.
#[derive(Default)]
struct MockMulticall {
	fails: bool,
	calls_per_request: Vec<usize>,
}

impl MockMulticall {
	fn decode_request(&mut self, request: &[u8]) -> Result<Vec<ContractCall>, EvmContractError> {
		if self.fails {
			return Err(EvmContractError::Dispatch { detail: "0x00".to_string() });
		}
		let calls = aggregate3Call::abi_decode(request).unwrap().calls;
		self.calls_per_request.push(calls.len());
		Ok(calls
			.into_iter()
			.map(|Call3 { target, allowFailure, callData }| {
				assert!(allowFailure, "a view that fails must not fail the other views");
				ContractCall {
					contract: target.into_array(),
					input: callData.into(),
					allow_failure: allowFailure,
				}
			})
			.collect())
	}

	fn encode_results(results: Vec<Result<Vec<u8>, EvmContractError>>) -> Vec<u8> {
		let results: Vec<CallResult> = results
			.into_iter()
			.map(|result| CallResult {
				success: result.is_ok(),
				returnData: result.unwrap_or_default().into(),
			})
			.collect();
		aggregate3Call::abi_encode_returns(&results)
	}
}

struct ProfileContracts {
	deployed: bool,
	tld_reverts: bool,
	registry: Address,
	resolver: Address,
	text: Option<Result<String, EvmContractError>>,
	batches: usize,
	multicall: MockMulticall,
}

impl ProfileContracts {
	fn new(text: Result<String, EvmContractError>) -> Self {
		Self {
			deployed: true,
			tld_reverts: false,
			registry: Address::repeat_byte(0x33),
			resolver: Address::repeat_byte(0x44),
			text: Some(text),
			batches: 0,
			multicall: MockMulticall::default(),
		}
	}

	async fn aggregate3(&mut self, request: Vec<u8>) -> Result<Vec<u8>, EvmContractError> {
		let calls = self.multicall.decode_request(&request)?;
		let mut results = Vec::new();
		for ContractCall { contract, input, .. } in calls {
			results.push(self.view(&contract, input).await);
		}
		Ok(MockMulticall::encode_results(results))
	}
}

#[async_trait::async_trait]
impl DotnsTransport for ProfileContracts {
	async fn storage(&mut self, key: Vec<u8>) -> Result<Option<Vec<u8>>, DotnsError> {
		assert_eq!(key, dispatcher_address_key());
		Ok(self.deployed.then(|| vec![0x11; 20]))
	}

	async fn views(
		&mut self,
		dest: &[u8; 20],
		inputs: Vec<Vec<u8>>,
	) -> Vec<Result<Vec<u8>, EvmContractError>> {
		self.batches += 1;
		assert_eq!(inputs.len(), 3);
		let mut results = Vec::new();
		for input in inputs {
			results.push(self.view(dest, input).await);
		}
		results
	}

	async fn view(&mut self, dest: &[u8; 20], input: Vec<u8>) -> Result<Vec<u8>, EvmContractError> {
		if dest == &MULTICALL_ADDRESS {
			return self.aggregate3(input).await;
		}
		if dest == &[0x11; 20] &&
			DotnsPopController::protocolRegistryCall::abi_decode(&input).is_ok()
		{
			return Ok(DotnsPopController::protocolRegistryCall::abi_encode_returns(
				&Address::repeat_byte(0x22),
			));
		}
		if dest == &[0x22; 20] {
			if ProtocolRegistry::tldCall::abi_decode(&input).is_ok() {
				if self.tld_reverts {
					return Err(EvmContractError::Reverted {
						detail: "tld view absent".to_string(),
					});
				}
				return Ok(ProtocolRegistry::tldCall::abi_encode_returns(&".paseo".to_string()));
			}
			if let Ok(call) = ProtocolRegistry::getCall::abi_decode(&input) {
				if call.key == B256::right_padding_from(b"registry") {
					return Ok(ProtocolRegistry::getCall::abi_encode_returns(&self.registry));
				}
				assert_eq!(call.key, B256::right_padding_from(b"contentResolver"));
				return Ok(ProtocolRegistry::getCall::abi_encode_returns(&self.resolver));
			}
		}
		let node = username_node(".paseo", "alice.01");
		if dest == &[0x33; 20] {
			let call = DotnsRegistry::resolverCall::abi_decode(&input).unwrap();
			assert_eq!(call.node, B256::from(node));
			return Ok(DotnsRegistry::resolverCall::abi_encode_returns(&Address::repeat_byte(
				0x55,
			)));
		}
		let call = ContentResolver::textCall::abi_decode(&input).unwrap();
		assert_eq!(dest, &[0x44; 20], "profiles use the deployment's content resolver");
		assert_eq!((call.node, call.key), (B256::from(node), PROFILE_RECORD_KEY.to_string()));
		self.text
			.take()
			.expect("profile read once")
			.map(|text| ContentResolver::textCall::abi_encode_returns(&text))
	}
}

#[tokio::test]
async fn a_default_reverse_resolver_does_not_hide_the_public_profile() {
	let record =
		ProfileRecord { entries: vec![subxt::utils::WrapperKeepOpaque::from_encoded(vec![7, 8])] };
	let mut transport = ProfileContracts::new(Ok(STANDARD.encode(record.encode())));

	assert_eq!(
		PublicProfilesService::read_record_from(&mut transport, None, "alice.01")
			.await
			.unwrap(),
		record
	);
}

#[tokio::test]
async fn a_profile_location_uses_the_deployments_contracts_and_tld() {
	let mut transport = ProfileContracts::new(Ok(String::new()));

	let location = ProfileRecordLocation::resolve(&mut transport, None, "alice.01").await;
	assert_eq!(
		(location.unwrap(), transport.batches),
		(
			Some(ProfileRecordLocation {
				node: username_node(".paseo", "alice.01"),
				registry: [0x33; 20],
				resolver: [0x44; 20],
			}),
			1
		)
	);
}

/// The two component reads do not depend on each other, so a stack with a
/// Multicall3 contract sends them as one request. `tld()` stays a separate
/// view, because the lookup reads its revert as an answer.
#[tokio::test]
async fn a_profile_location_reads_its_components_in_one_multicall_request() {
	let mut transport = ProfileContracts::new(Ok(String::new()));
	let multicall_client = MulticallClient::new(MULTICALL_ADDRESS);

	let location =
		ProfileRecordLocation::resolve(&mut transport, Some(&multicall_client), "alice.01").await;
	assert_eq!(
		(location.unwrap(), transport.batches, transport.multicall.calls_per_request),
		(
			Some(ProfileRecordLocation {
				node: username_node(".paseo", "alice.01"),
				registry: [0x33; 20],
				resolver: [0x44; 20],
			}),
			0,
			vec![2]
		)
	);
}

/// A multicall request that fails as a whole leaves both components unknown,
/// so the lookup fails and keeps the failed request as its source.
#[tokio::test]
async fn a_failed_multicall_request_fails_the_profile_location() {
	let mut transport = ProfileContracts::new(Ok(String::new()));
	transport.multicall.fails = true;
	let multicall_client = MulticallClient::new(MULTICALL_ADDRESS);

	let error = ProfileRecordLocation::resolve(&mut transport, Some(&multicall_client), "alice.01")
		.await
		.unwrap_err();
	let source = core::error::Error::source(&error).expect("dotNS error is retained");

	std::assert_matches!(
		source.downcast_ref::<Box<DotnsError>>().map(Box::as_ref),
		Some(DotnsError::Multicall(MulticallError::CallError(
			EvmContractError::Dispatch { detail }
		))) if detail == "0x00"
	);
}

#[tokio::test]
async fn missing_profile_contracts_skip_the_tld_fallback() {
	for (registry, resolver) in
		[(Address::ZERO, Address::repeat_byte(0x44)), (Address::repeat_byte(0x33), Address::ZERO)]
	{
		let mut transport = ProfileContracts {
			tld_reverts: true,
			registry,
			resolver,
			..ProfileContracts::new(Ok(String::new()))
		};

		assert_eq!(
			ProfileRecordLocation::resolve(&mut transport, None, "alice.01").await.unwrap(),
			None
		);
	}
}

#[tokio::test]
async fn an_absent_gateway_or_record_has_an_empty_profile() {
	for deployed in [true, false] {
		let mut transport =
			ProfileContracts { deployed, ..ProfileContracts::new(Ok(String::new())) };

		assert_eq!(
			PublicProfilesService::read_record_from(&mut transport, None, "alice.01")
				.await
				.unwrap(),
			ProfileRecord::default()
		);
	}
}

#[tokio::test]
async fn profiles_accept_the_usernames_the_identity_reader_returns() {
	for username in ["alice01", "alice-smith", &"a".repeat(63), "alice.01"] {
		let mut transport =
			ProfileContracts { deployed: false, ..ProfileContracts::new(Ok(String::new())) };

		assert_eq!(
			ProfileRecordLocation::resolve(&mut transport, None, username).await.unwrap(),
			None
		);
	}
}

#[tokio::test]
async fn a_profile_location_rejects_invalid_usernames_even_without_a_gateway() {
	let mut transport =
		ProfileContracts { deployed: false, ..ProfileContracts::new(Ok(String::new())) };

	std::assert_matches!(
		ProfileRecordLocation::resolve(&mut transport, None, "alice.1").await,
		Err(PublicProfileError::InvalidUsername)
	);
}

#[tokio::test]
async fn a_failed_content_read_is_not_an_absent_record() {
	for reverted in [true, false] {
		let failure = if reverted {
			EvmContractError::Reverted { detail: "profile unavailable".to_string() }
		} else {
			EvmContractError::Chain(RuntimeFailure::unavailable_with_reason(
				"profile",
				"RPC disconnected",
			))
		};
		let expected = failure.to_string();
		let mut transport = ProfileContracts::new(Err(failure));
		let location = ProfileRecordLocation::resolve(&mut transport, None, "alice.01")
			.await
			.unwrap()
			.unwrap();

		let error = location.read(&mut transport).await.unwrap_err();
		let DotnsError::TextRecord(DotnsCallError::View(error)) = error else {
			panic!("unexpected profile error: {error:?}");
		};
		assert_eq!(error.to_string(), expected);
	}
}

#[tokio::test]
async fn a_profile_failure_retains_the_contract_error_source() {
	let mut transport = ProfileContracts::new(Err(EvmContractError::Reverted {
		detail: "profile unavailable".into(),
	}));
	let error = PublicProfilesService::read_record_from(&mut transport, None, "alice.01")
		.await
		.unwrap_err();
	let source = core::error::Error::source(&error).expect("dotNS error is retained");

	std::assert_matches!(
		source.downcast_ref::<Box<DotnsError>>().map(Box::as_ref),
		Some(DotnsError::TextRecord(DotnsCallError::View(EvmContractError::Reverted { detail })))
			if detail == "profile unavailable"
	);
}

#[cfg(not(target_arch = "wasm32"))]
#[tokio::test]
async fn a_profile_failure_retains_the_database_error_source() {
	let mut profiles = profile_services().public_profiles.clone().observe(
		"alice.01".to_owned(),
		PublicProfileResolutionOptions { force_fresh: false, skip_stale: false },
	);
	let error = profiles.next().await.unwrap().unwrap_err();
	let source = core::error::Error::source(&error).expect("database error is retained");

	std::assert_matches!(source.downcast_ref::<DbError>(), Some(DbError::NotConfigured));
}

#[tokio::test]
async fn raw_profile_text_keeps_malformed_data_visible_to_writers() {
	let mut transport = ProfileContracts::new(Ok("not a profile".to_string()));
	let location = ProfileRecordLocation::resolve(&mut transport, None, "alice.01")
		.await
		.unwrap()
		.unwrap();

	assert_eq!(location.read(&mut transport).await.unwrap(), Some("not a profile".to_string()));
}

#[cfg(not(target_arch = "wasm32"))]
fn profile_services() -> Arc<RuntimeServices> {
	services_with_platform(Arc::new(StubPlatform {
		chain_connect_error: Some("offline"),
		..Default::default()
	}))
}

#[cfg(not(target_arch = "wasm32"))]
const PEOPLE_GENESIS: [u8; 32] = [1; 32];
#[cfg(not(target_arch = "wasm32"))]
const BULLETIN_GENESIS: [u8; 32] = [2; 32];
#[cfg(not(target_arch = "wasm32"))]
const ASSET_HUB_GENESIS: [u8; 32] = [3; 32];

#[cfg(not(target_arch = "wasm32"))]
fn services_with_platform(platform: Arc<StubPlatform>) -> Arc<RuntimeServices> {
	let stack = test_stack("paseo", PEOPLE_GENESIS, BULLETIN_GENESIS, ASSET_HUB_GENESIS);
	services_on_stack(platform, stack)
}

#[cfg(not(target_arch = "wasm32"))]
fn services_on_stack(
	platform: Arc<StubPlatform>,
	stack: crate::platform::Stack,
) -> Arc<RuntimeServices> {
	RuntimeServices::new(
		platform,
		HostInfo {
			name: "Profile test".into(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Unknown,
		},
		stack,
		Spawner::for_test(),
	)
}

#[test]
fn a_lite_username_resolves_part_by_part() {
	let tld = ".paseo";
	let expected = namehash_under(&namehash_under(&tld_node(tld), "01"), "alice");

	assert_eq!(username_node(tld, "alice.01"), expected);
	assert_eq!(username_node(tld, "alicebc"), namehash_under(&tld_node(tld), "alicebc"));
}
