use alloy_primitives::Address;
use futures::executor::block_on;

use super::*;

const REGISTRY: [u8; 20] = [1; 20];
const BASE_RESOLVER: [u8; 20] = [2; 20];
const APP_RESOLVER: [u8; 20] = [3; 20];
const LEGACY_RESOLVER: [u8; 20] = [4; 20];
const OWNER: [u8; 20] = [5; 20];
const CID: &str = "bafk2bzaceaaacaqdaqcqmbyibefawdanbyhraeiscmkbkfqxdamrugy4dupb6";
const ROOT: &str = r#"{"$v":1,"displayName":"Browse"}"#;
const APP: &str = r#"{"$v":2,"kind":"app","appVersion":[1,2,3]}"#;

fn base_node() -> B256 {
	"0x1850561ffded63ac23dac8fd5e793fca1f349729ed6ade91c45f44a9f7b6b781"
		.parse()
		.unwrap()
}

fn context() -> DotnsReleaseContext<'static> {
	DotnsReleaseContext {
		tld: "paseo",
		deployment: DotnsReleaseDeployment::Registry {
			registry: REGISTRY,
			fixed_legacy_resolver: Some(LEGACY_RESOLVER),
		},
	}
}

fn contenthash() -> Bytes {
	let mut hash = vec![0xe3, 0x01];
	hash.extend(CID.parse::<cid::Cid>().unwrap().to_bytes());
	hash.into()
}

fn resolver_return(address: [u8; 20]) -> Vec<u8> {
	DotnsRegistry::resolverCall::abi_encode_returns(&Address::from(address))
}

fn owner_return() -> Vec<u8> {
	DotnsRegistry::ownerCall::abi_encode_returns(&Address::from(OWNER))
}

#[test]
fn versioned_release_reads_app_content_under_the_base_owner() {
	let base = base_node();
	let app: B256 = namehash_under(base.as_ref(), "app").into();
	let result = block_on(context().resolve("Browse.Paseo.", async |dest, input| {
		let response = match dest {
			REGISTRY => {
				if let Ok(call) = DotnsRegistry::resolverCall::abi_decode(&input) {
					match call.node {
						node if node == base => resolver_return(BASE_RESOLVER),
						node if node == app => resolver_return(APP_RESOLVER),
						_ => panic!("unexpected resolver node"),
					}
				} else {
					assert_eq!(DotnsRegistry::ownerCall::abi_decode(&input).unwrap().node, base);
					owner_return()
				}
			},
			BASE_RESOLVER => {
				let text = ContentResolver::textCall::abi_decode(&input).unwrap();
				assert_eq!((text.node, text.key.as_str()), (base, "manifest"));
				ContentResolver::textCall::abi_encode_returns(&ROOT.into())
			},
			APP_RESOLVER => {
				if let Ok(text) = ContentResolver::textCall::abi_decode(&input) {
					assert_eq!((text.node, text.key.as_str()), (app, "executable"));
					ContentResolver::textCall::abi_encode_returns(&APP.into())
				} else {
					assert_eq!(
						ContentResolver::contenthashCall::abi_decode(&input).unwrap().node,
						app
					);
					ContentResolver::contenthashCall::abi_encode_returns(&contenthash())
				}
			},
			_ => panic!("unexpected resolver"),
		};
		Ok(Some(response))
	}));
	assert!(matches!(result, Ok(Some(DotnsAppRelease::Versioned {
		cid, owner: OWNER, app_version, executable_manifest,
	})) if cid == CID && app_version == "1.2.3" && executable_manifest == APP));
}

#[test]
fn confirmed_legacy_records_can_use_the_fixed_resolver() {
	let result = block_on(context().resolve("browse.paseo", async |dest, input| {
		let response = match dest {
			REGISTRY if DotnsRegistry::resolverCall::abi_decode(&input).is_ok() => {
				resolver_return(BASE_RESOLVER)
			},
			REGISTRY => owner_return(),
			BASE_RESOLVER if ContentResolver::textCall::abi_decode(&input).is_ok() => {
				return Ok(None);
			},
			BASE_RESOLVER => ContentResolver::contenthashCall::abi_encode_returns(&Bytes::new()),
			LEGACY_RESOLVER => {
				assert_eq!(
					ContentResolver::contenthashCall::abi_decode(&input).unwrap().node,
					base_node()
				);
				ContentResolver::contenthashCall::abi_encode_returns(&contenthash())
			},
			_ => panic!("unexpected resolver"),
		};
		Ok(Some(response))
	}));
	assert_eq!(
		result.unwrap(),
		Some(DotnsAppRelease::Legacy { cid: CID.into(), owner: Some(OWNER) })
	);
}

#[test]
fn a_missing_app_does_not_downgrade_a_versioned_product() {
	let result = block_on(context().resolve("browse.paseo", async |dest, input| match dest {
		REGISTRY => {
			let node = DotnsRegistry::resolverCall::abi_decode(&input).unwrap().node;
			Ok(Some(resolver_return(if node == base_node() { BASE_RESOLVER } else { [0; 20] })))
		},
		BASE_RESOLVER => Ok(Some(ContentResolver::textCall::abi_encode_returns(&ROOT.into()))),
		_ => panic!("a versioned release must not fall back"),
	}));
	assert_eq!(result.unwrap(), None);
}

#[test]
fn provider_errors_and_malformed_records_are_not_missing() {
	for (text, expect_manifest) in
		[(Err("timed out".to_string()), false), (Ok(Some("{bad".to_string())), true)]
	{
		let result = block_on(context().resolve("browse.paseo", async |dest, _| {
			match dest {
				REGISTRY => Ok(Some(resolver_return(BASE_RESOLVER))),
				BASE_RESOLVER => text
					.clone()
					.map(|text| text.as_ref().map(ContentResolver::textCall::abi_encode_returns)),
				_ => panic!("failures must not fall back"),
			}
		}));
		if expect_manifest {
			assert!(matches!(result, Err(DotnsReleaseError::Manifest { record: "root", .. })));
		} else {
			assert!(
				matches!(result, Err(DotnsReleaseError::View { reason, .. }) if reason == "timed out")
			);
		}
	}
}

#[test]
fn fixed_resolver_distinguishes_missing_content_from_a_malformed_cid() {
	let lookup = DotnsReleaseContext {
		tld: "paseo",
		deployment: DotnsReleaseDeployment::FixedLegacy { resolver: LEGACY_RESOLVER },
	};
	let missing = block_on(lookup.resolve("browse.paseo", async |_, _| {
		Ok(Some(ContentResolver::contenthashCall::abi_encode_returns(&Bytes::new())))
	}));
	assert_eq!(missing.unwrap(), None);
	let mut trailing = contenthash().to_vec();
	trailing.push(0);
	let malformed = block_on(lookup.resolve("browse.paseo", async |_, _| {
		Ok(Some(ContentResolver::contenthashCall::abi_encode_returns(&trailing.clone().into())))
	}));
	assert!(matches!(malformed, Err(DotnsReleaseError::Contenthash)));
}
