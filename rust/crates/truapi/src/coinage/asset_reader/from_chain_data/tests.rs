use super::*;
use crate::{coinage::testing::chain_params, runtime::membership::RingState};

const FULL_SINCE: u64 = 1_000;

fn coin(instance: u32, value: i8) -> Option<ChainCoin> {
	Some(ChainCoin { instance, value, age: 2, locked_until: Some(50) })
}

/// A claim of a coin that the layer cannot use ends at once, so such a coin must
/// not read as absent. The claim would wait for it until its deadline.
#[test]
fn a_coin_the_layer_cannot_use_reads_as_one_of_another_instance() {
	let params = chain_params();
	let usable =
		CoinOnChain { exponent: Exponent::new(3).unwrap(), age: 2, locked_until: Some(50) };
	assert_eq!(CoinRead::from_chain_data(None, &params), CoinRead::Absent);
	assert_eq!(CoinRead::from_chain_data(coin(0, 3), &params), CoinRead::Present(usable));
	assert_eq!(CoinRead::from_chain_data(coin(1, 3), &params), CoinRead::OtherInstance);
	assert_eq!(CoinRead::from_chain_data(coin(0, -1), &params), CoinRead::OtherInstance);
}

#[test]
fn an_entry_reads_with_its_position_its_lock_and_the_end_of_its_ring() {
	let params = chain_params();
	let ring = RingState {
		ring_index: 7,
		revision: 4,
		members: 9,
		included: 8,
		immutable_since: Some(FULL_SINCE),
	};
	let inclusion = Some(MemberInclusion::Included { page: 1, position: 2, ring });
	let entry = EntryOnChain {
		ring: 7,
		revision: 4,
		page: 1,
		position: 2,
		members: 9,
		included: 8,
		closed: true,
		expires_at: Some(FULL_SINCE + params.config().ring_lifetime.as_secs()),
		locked_until: None,
		unloaded: Some(3),
	};
	let read = |alias| {
		let entry = ChainEntry { inclusion, alias, unloaded_in_ring: Some(3) };
		EntryRead::from_chain_data(entry, &params)
	};
	let locked = EntryOnChain { locked_until: Some(60), ..entry };

	assert_eq!(read(None), EntryRead::Included(entry));
	assert_eq!(read(Some(AliasState::Locked(60))), EntryRead::Included(locked));
	assert_eq!(read(Some(AliasState::Unloaded)), EntryRead::Unloaded(entry));
}
