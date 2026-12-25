//! A5 · Split planning: which coins to split, and into what, so that some
//! subset of the coins sums exactly to an amount.
//!
//! The plan is the one contract 5 defines: one split per run of forced
//! exponents. `docs/design/coinage/formal-split-algo.md` proves that it
//! creates the fewest new coins (Theorems A and B), and
//! `intuitive-split-algo.md` explains why.

use super::{ChainParams, Exponent};

/// One coin of exponent `consume`, split into coins of the exponents in
/// `produce`, which are listed in ascending order and sum to its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
	/// The exponent of the coin the split consumes.
	pub consume: Exponent,
	/// The exponents of the coins it creates, ascending.
	pub produce: Vec<Exponent>,
}

/// The plan that makes `amount` payable from coins counted by `counts`. None
/// when the coins are worth less than `amount`, or when `counts` has a coin
/// above the largest legal exponent.
///
/// `counts` gives the number of splittable coins of each exponent; an
/// exponent may appear more than once, and its counts add up. The planner sees
/// counts, never coins: a split names the exponent of the coin it consumes,
/// and the caller chooses which coin of that exponent it is. The splits are
/// listed in ascending order of the exponent they consume, and none consumes
/// another's output, so they can all be submitted at once.
pub fn plan_splits(
	amount: u64,
	counts: &[(Exponent, u32)],
	params: &ChainParams,
) -> Option<Vec<Split>> {
	let held = count_by_exponent(counts, params.largest_exponent())?;
	if u128::from(amount) > coins_value(&held) {
		return None;
	}
	let forced = forced_exponents(amount, &held);
	let splits = consecutive_runs(&forced).map(|(lowest, highest)| split_for_run(lowest, highest));
	Some(splits.collect())
}

/// How many coins `counts` holds of each exponent, by exponent from 0 to
/// `largest`, or none when it counts a coin above `largest`.
fn count_by_exponent(counts: &[(Exponent, u32)], largest: Exponent) -> Option<Vec<u128>> {
	let mut held = vec![0u128; usize::from(largest.get()) + 1];
	for (exponent, count) in counts {
		*held.get_mut(usize::from(exponent.get()))? += u128::from(*count);
	}
	Some(held)
}

/// What the coins of `held` are worth, in cents. A coin of exponent `e` is
/// worth `2^e`.
fn coins_value(held: &[u128]) -> u128 {
	held.iter().zip(0u32..).map(|(count, exponent)| count << exponent).sum()
}

/// The forced exponents of contract 5, ascending. An exponent is forced when
/// the coins below it are worth less than the part of `amount` that only they
/// can pay, so a coin of it or above has to be split.
fn forced_exponents(amount: u64, held: &[u128]) -> Vec<u8> {
	let exponents_above_zero = (1u8..).take(held.len() - 1);
	exponents_above_zero
		.filter(|&exponent| {
			let coins_below = &held[..usize::from(exponent)];
			u128::from(remainder_for_smaller_coins(amount, exponent)) > coins_value(coins_below)
		})
		.collect()
}

/// The part of `amount` that coins of `exponent` and above cannot pay, because
/// each of them is worth a multiple of `2^exponent` cents.
fn remainder_for_smaller_coins(amount: u64, exponent: u8) -> u64 {
	let coin_value = 1u64 << exponent;
	amount % coin_value
}

/// The maximal runs of consecutive exponents in `forced`, which is ascending,
/// as their lowest and highest exponent.
fn consecutive_runs(forced: &[u8]) -> impl Iterator<Item = (u8, u8)> + '_ {
	forced
		.chunk_by(|lower, upper| lower + 1 == *upper)
		.map(|run| (run[0], run[run.len() - 1]))
}

/// The split for the run from `lowest` to `highest`: one coin of `highest`
/// into two coins of `lowest - 1` and one of each exponent from `lowest` to
/// `highest - 1`.
fn split_for_run(lowest: u8, highest: u8) -> Split {
	let exponent = |raw: u8| Exponent::new(raw).expect("a run lies within the legal exponents");
	let produce = core::iter::once(lowest - 1).chain(lowest - 1..highest).map(exponent).collect();
	Split { consume: exponent(highest), produce }
}

#[cfg(test)]
mod tests;
