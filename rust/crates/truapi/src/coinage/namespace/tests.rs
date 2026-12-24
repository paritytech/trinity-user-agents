use super::*;

const PHRASE: &str = "bottom drive obey lake curtain smoke basket hold race lonely fit walk";

fn entropy() -> Vec<u8> {
	bip39::Mnemonic::parse(PHRASE).expect("a BIP-39 phrase").to_entropy()
}

fn hex(bytes: &[u8]) -> String {
	bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn the_datastore_account_matches_the_shipped_wallet() {
	let (secret, account) = datastore_key(&entropy()).unwrap();
	assert_eq!(hex(&account), "82fde43d07766255566803c486f9427cfb7026328a3d87cddd34b362acbdb54d");
	let expected_secret = concat!(
		"1f11025a1b4ac9f03e0318998b35c52db71a7abcbc83aa9627becbd21e012909",
		"2dddcd798787957c4b5d3b960b4b78d0c925adeb662079c192c01ba13c4f9abe",
	);
	assert_eq!(hex(secret.as_bytes()), expected_secret);
}

#[test]
fn a_coin_account_matches_the_shipped_wallet() {
	let (_, account) = coin_key(&entropy(), PurseId::MAIN, InstallationId([0x5a; 32]), 7).unwrap();
	assert_eq!(hex(&account), "4eced11d18ac64e54559cc45eb79415ca66d9354e74394dc8729b69a0fbd9107");
}

/// The vector the shipped wallets are to pin as well, so a recovered seed
/// finds the entries another platform loaded.
#[test]
fn an_entry_seed_is_pinned_for_the_shipped_wallets() {
	let seed = entry_seed(&entropy(), PurseId::MAIN, InstallationId([0x5a; 32]), 7);
	assert_eq!(
		hex(seed.as_bytes()),
		"7c9e2011ed19b98e95bd8d2bfcbbfb9cedca4617061d2388b58cf68ff0b96754"
	);
}

#[test]
fn chain_codes_follow_the_junction_values() {
	let mut coinage = vec![0x1c, 0x63, 0x6f, 0x69, 0x6e, 0x61, 0x67, 0x65];
	coinage.resize(32, 0);
	assert_eq!(Junction::Name(COINS).chain_code().to_vec(), coinage);
	let mut main = vec![0xff, 0xff, 0xff, 0xff];
	main.resize(32, 0);
	assert_eq!(Junction::Number(u64::from(PurseId::MAIN.0)).chain_code().to_vec(), main);
	assert_eq!(Junction::Installation(InstallationId([7; 32])).chain_code(), [7; 32]);
}

#[test]
fn a_coin_key_has_the_same_scalar_and_account_on_every_derivation() {
	let entropy = entropy();
	let installation = InstallationId([1; 32]);
	let (first, first_account) = coin_key(&entropy, PurseId(3), installation, 9).unwrap();
	let (second, second_account) = coin_key(&entropy, PurseId(3), installation, 9).unwrap();
	assert_eq!(first_account, second_account);
	assert_eq!(first.as_bytes()[..32], second.as_bytes()[..32]);
	let secret = schnorrkel::SecretKey::from_bytes(first.as_bytes()).unwrap();
	assert_eq!(secret.to_public().to_bytes(), first_account);
}

#[test]
fn an_entry_seed_is_the_entropy_hashed_once_per_junction() {
	let entropy = entropy();
	let installation = InstallationId([2; 32]);
	let mut expected = entropy.clone();
	for code in [
		Junction::Name(ENTRIES).chain_code(),
		Junction::Number(5).chain_code(),
		installation.0,
		Junction::Number(11).chain_code(),
	] {
		expected = blake2b_simd::Params::new().hash_length(32).key(&code).hash(&expected).as_bytes().to_vec();
	}
	assert_eq!(entry_seed(&entropy, PurseId(5), installation, 11).as_bytes().to_vec(), expected);
}

#[test]
fn entropy_of_the_wrong_length_is_refused() {
	assert_eq!(datastore_key(&[0; 15]).map(|(_, account)| account), Err(InvalidEntropy));
}

#[test]
fn secrets_never_show_in_debug_output() {
	let (secret, _) = datastore_key(&entropy()).unwrap();
	assert_eq!(format!("{secret:?}"), "CoinSecret(..)");
	let seed = entry_seed(&entropy(), PurseId::MAIN, InstallationId([0; 32]), 0);
	assert_eq!(format!("{seed:?}"), "EntrySeed(..)");
}

/// A stored coin secret and one inside a cheque are the 64 raw bytes, which
/// both shipped wallets read.
#[test]
fn a_coin_secret_encodes_as_its_raw_bytes() {
	let secret = CoinSecret::from([7; 64]);

	let encoded = secret.encode();

	assert_eq!(encoded, [7; 64]);
	assert_eq!(CoinSecret::decode(&mut encoded.as_slice()), Ok(secret));
}
