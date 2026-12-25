use super::*;

/// The stored bytes of a claim into `[7; 32]` with the deadline 1,800,000,000:
/// the account, then the little-endian time.
const STORED_NFT_CLAIM: &str =
	"070707070707070707070707070707070707070707070707070707070707070700d2496b00000000";

/// A claim that is open while the app updates must keep its deadline. If its
/// parameters no longer decoded, the policy would give it up.
#[test]
fn a_stored_nft_claim_still_decodes() {
	let stored = PolicyParams(hex::decode(STORED_NFT_CLAIM).unwrap());
	let expected = ClaimParams {
		target: AccountId32([7; 32]),
		retry_timeout: PgasClaimRetryTimeout::Until(1_800_000_000),
	};

	assert_eq!(ClaimParams::try_from(&stored).unwrap(), expected);
	assert_eq!(PolicyParams::from(expected), stored);
}

#[test]
fn a_claim_without_a_limit_is_stored_and_read_back() {
	let params = ClaimParams {
		target: AccountId32([7; 32]),
		retry_timeout: PgasClaimRetryTimeout::Indefinite,
	};
	let stored = PolicyParams::from(params.clone());

	assert_eq!(ClaimParams::try_from(&stored).unwrap(), params);
}
