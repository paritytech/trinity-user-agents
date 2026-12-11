use super::*;
use crate::{stack::HostChain, time::ManualTimer};

/// The descriptors name the DUB by its base URL with a trailing slash, as the
/// apps' own clients take it, and the endpoint sits under it.
#[test]
fn the_endpoint_is_under_the_dubs_base_url() {
	let urls = ["https://identity.parity-prod.parity.io/", "https://dub.test/base/", "not a url"]
		.map(attester_url);

	assert_eq!(
		urls,
		[
			Some("https://identity.parity-prod.parity.io/api/v1/attester".to_string()),
			Some("https://dub.test/base/api/v1/attester".to_string()),
			None,
		]
	);
}

/// What Paseo's DUB answers, and answers that name no account. Reading
/// anything else as an account would check the wrong one on People.
#[test]
fn only_a_32_byte_account_in_hex_is_an_attester() {
	let account = "b6b08cb3c4503b9dfaa2847b454400046cb591a3f502172ecb6374674faa5403";
	let answers = [
		format!(r#"{{"attester":"0x{account}"}}"#),
		format!(r#"{{"attester":"{account}"}}"#),
		format!(r#"{{"attester":"0x{}"}}"#, &account[2..]),
		r#"{"attester":"0xzz"}"#.to_string(),
		r#"{"verifier":"0x00"}"#.to_string(),
		"<html>".to_string(),
	];

	let read = answers.map(|answer| attester_in(answer.as_bytes()));

	let expected: [u8; 32] = hex::decode(account)
		.expect("the account is hex")
		.try_into()
		.expect("the account is 32 bytes");
	assert_eq!(read, [Some(expected), Some(expected), None, None, None, None]);
}

/// The key Paseo Next's People chain stores the allowance of its DUB's
/// attester under, as `state_getKeysPaged` lists it. A key built any other
/// way reads an empty entry, and every DUB would look unattested.
#[test]
fn the_key_is_the_one_people_stores_the_allowance_under() {
	let attester: [u8; 32] =
		hex::decode("b6b08cb3c4503b9dfaa2847b454400046cb591a3f502172ecb6374674faa5403")
			.expect("the attester is hex")
			.try_into()
			.expect("the attester is 32 bytes");

	assert_eq!(
		hex::encode(attestation_allowance_key(&attester)),
		"276fc15f94f88f19ef554a8ff43748556c50aa85bc16da3a9911e2939926dd7e\
		 d113ee68ed20f91e09b20cb29d478327\
		 b6b08cb3c4503b9dfaa2847b454400046cb591a3f502172ecb6374674faa5403"
	);
}

/// The key every chain keeps block 0's hash under, as Paseo Next's People
/// chain answers it with its genesis hash. A key built any other way reads
/// nothing, and People would never count as the stack's.
#[test]
fn the_genesis_key_is_the_one_a_chain_keeps_block_zeros_hash_under() {
	assert_eq!(
		hex::encode(block_zero_hash_key()),
		"26aa394eea5630e07c48ae0c9558cef7a44704b568d21667356a5a050c118746b4def25cfda6ef3a00000000"
	);
}

const DUB: &str = "https://dub.test/";

const ATTESTER: [u8; 32] = [0xa7; 32];

const PEOPLE_GENESIS: [u8; 32] = [0xa1; 32];

/// The services of a stack whose DUB is [`DUB`] and whose People chain has
/// `people_genesis`, or that names no People chain.
fn services(people_genesis: Option<[u8; 32]>) -> StackServices {
	let people = people_genesis.map(|genesis_hash| HostChain {
		role: "People".to_owned(),
		chain_id: "people".to_owned(),
		genesis_hash,
		rpc: vec!["wss://people.test.invalid".to_owned()],
		cache_key: "people".to_owned(),
	});
	StackServices {
		chains: people.into_iter().collect(),
		hop_nodes: vec![],
		dub: DUB.to_owned(),
		turn: "https://turn.test/".to_owned(),
		ipfs_gateway: "https://ipfs.test/ipfs/".to_owned(),
		dotns_content_resolver: [0xd2; 20],
		dotns_registry: None,
		account_data_store: None,
		coinage_instance: 3,
	}
}

/// A host whose DUB names [`ATTESTER`], or fails while `dub_down`, and whose
/// People reader reads the chain with `genesis`, or one that holds no hash
/// for block 0, and answers `attestations` for the attester's entry.
struct ClaimHost {
	dub_down: bool,
	genesis: Option<[u8; 32]>,
	attestations: Result<Option<Vec<u8>>, String>,
}

#[async_trait::async_trait]
impl StackFetcher for ClaimHost {
	async fn fetch_stack_descriptor(
		&self,
		request: StackFetchRequest,
	) -> Result<StackFetchResponse, GenericError> {
		assert_eq!(request.url, "https://dub.test/api/v1/attester", "the claim asks the DUB alone");
		if self.dub_down {
			return Err(GenericError::from("the DUB is down".to_owned()));
		}
		let answer = format!(r#"{{"attester":"0x{}"}}"#, hex::encode(ATTESTER));
		Ok(StackFetchResponse::Document { bytes: answer.into_bytes(), etag: None })
	}
}

#[async_trait::async_trait]
impl PeopleStorage for ClaimHost {
	async fn storage(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, GenericError> {
		if key == block_zero_hash_key() {
			return Ok(self.genesis.map(Vec::from));
		}
		if key == attestation_allowance_key(&ATTESTER) {
			return self.attestations.clone().map_err(GenericError::from);
		}
		Ok(None)
	}
}

fn check_claim(services: &StackServices, host: ClaimHost) -> Result<[u8; 32], DubCheckError> {
	let timer = ManualTimer::default();
	futures::executor::block_on(check_dub_for_claim(services, &host, &host, &timer))
}

/// A claim names the attester the DUB gives. The stack's People that holds
/// no attestations for it, whether it has no entry or one at zero, refuses
/// what the DUB attests, so the claim stops before the user signs. People
/// that cannot be read, whose genesis hash cannot be read, or whose entry is
/// not a count, is unavailable, not wrong, so the claim goes ahead and People
/// decides. A host that reads another chain as People, as an app whose own chain list lags the
/// stack does, says nothing about the stack's People, and neither does a stack that
/// names no People. Without an attester from the DUB there is nothing to
/// claim with.
#[test]
fn a_claim_goes_ahead_unless_the_stacks_people_holds_no_attestations_or_the_dub_names_no_attester()
{
	use parity_scale_codec::Encode;

	let stacks = services(Some(PEOPLE_GENESIS));
	let people =
		|attestations| ClaimHost { dub_down: false, genesis: Some(PEOPLE_GENESIS), attestations };
	let no_genesis = ClaimHost { genesis: None, ..people(Ok(Some(0u32.encode()))) };
	let other_chain = ClaimHost { genesis: Some([0xee; 32]), ..people(Ok(Some(0u32.encode()))) };
	let outcomes = [
		check_claim(&stacks, people(Ok(Some(3u32.encode())))),
		check_claim(&stacks, people(Ok(Some(0u32.encode())))),
		check_claim(&stacks, people(Ok(None))),
		check_claim(&stacks, people(Err("People is syncing".to_owned()))),
		check_claim(&stacks, people(Ok(Some(vec![0x01, 0x02])))),
		check_claim(&stacks, no_genesis),
		check_claim(&stacks, other_chain),
		check_claim(&services(None), people(Ok(None))),
		check_claim(&stacks, ClaimHost { dub_down: true, ..people(Ok(Some(3u32.encode()))) }),
	];

	let out_of_service = Err(DubCheckError::OutOfService { attester: ATTESTER });
	assert_eq!(
		outcomes,
		[
			Ok(ATTESTER),
			out_of_service.clone(),
			out_of_service,
			Ok(ATTESTER),
			Ok(ATTESTER),
			Ok(ATTESTER),
			Ok(ATTESTER),
			Ok(ATTESTER),
			Err(DubCheckError::Unreachable { reason: "the DUB is down".to_owned() }),
		]
	);
}
