//! The strategies that cover an amount from one pool of candidates, and the
//! order they are tried in.

use core::cmp::Reverse;

use super::{
	CoinSplit, Selection, SpendKind,
	candidates::{Candidate, candidates_value},
};
use crate::coinage::{
	Asset, Exponent, PurseId,
	classification::WalletFacts,
	denominations::denominations,
	ledger::AssetRecord,
	split::{Split, plan_splits},
	unload_groups::{UnloadTarget, divide_into_unloads},
};

/// One way to cover an amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strategy {
	/// Coins that already sum to the amount.
	ExactCoins,
	/// Coins, some of them split.
	SplitCoins,
	/// Entries alone, unloaded.
	Entries,
	/// Every coin, and entries for what the coins fall short of.
	CoinsAndEntries,
}

/// The strategies for a spend of this kind, in order.
///
/// A spend of the user pays with coins as far as they go. Entries cover the
/// whole amount only when there is no coin.
fn ordered_strategies(kind: SpendKind) -> &'static [Strategy] {
	use Strategy::{CoinsAndEntries, Entries, ExactCoins, SplitCoins};
	match kind {
		SpendKind::User => &[ExactCoins, SplitCoins, CoinsAndEntries],
		SpendKind::Product => &[Entries, ExactCoins, SplitCoins, CoinsAndEntries],
		SpendKind::PurseMove => &[ExactCoins, SplitCoins, Entries, CoinsAndEntries],
	}
}

/// The assets a strategy chose, and what they deliver.
pub struct Choice {
	inputs: Vec<Asset>,
	splits: Vec<CoinSplit>,
	outputs: Vec<Exponent>,
}

impl Choice {
	/// The selection of these assets from `purse`.
	pub fn into_selection(self, purse: PurseId) -> Selection {
		let Self { inputs, splits, outputs } = self;
		Selection { purse, inputs, splits, outputs }
	}
}

/// What trying to cover an amount led to.
pub enum Outcome {
	/// These assets cover it.
	Selected(Choice),
	/// Entries would cover it, but too few tokens are free to unload them.
	ShortOfTokens,
	/// The candidates do not cover it.
	Uncovered,
}

impl From<Option<Choice>> for Outcome {
	fn from(choice: Option<Choice>) -> Self {
		choice.map_or(Self::Uncovered, Self::Selected)
	}
}

/// What limits the unloads of a selection.
#[derive(Clone, Copy)]
pub struct UnloadLimits {
	/// How many unload tokens a new operation can count on, or none while that is not
	/// known.
	pub free_tokens: Option<usize>,
	/// What the unloads turn the entries into.
	pub target: UnloadTarget,
}

/// The candidates to choose from, and what limits their unloads.
pub struct Pool<'a> {
	coins: Vec<Candidate>,
	entries: Vec<Candidate>,
	unload_limits: UnloadLimits,
	facts: WalletFacts<'a>,
}

impl<'a> Pool<'a> {
	/// A pool of `candidates`, which are in selection's order.
	pub fn new(
		candidates: Vec<Candidate>,
		unload_limits: UnloadLimits,
		facts: WalletFacts<'a>,
	) -> Self {
		let (entries, coins) =
			candidates.into_iter().partition(|candidate| candidate.record.asset.is_entry());
		Self { coins, entries, unload_limits, facts }
	}

	/// What the first strategy that covers `amount` chooses.
	pub fn cover(&self, amount: u64, kind: SpendKind) -> Outcome {
		let mut failure = Outcome::Uncovered;
		for strategy in ordered_strategies(kind) {
			match self.apply(*strategy, amount) {
				Outcome::Selected(choice) => return Outcome::Selected(choice),
				Outcome::ShortOfTokens => failure = Outcome::ShortOfTokens,
				Outcome::Uncovered => {},
			}
		}
		failure
	}

	fn apply(&self, strategy: Strategy, amount: u64) -> Outcome {
		match strategy {
			Strategy::ExactCoins => self.exact_coins(amount).into(),
			Strategy::SplitCoins => self.split_coins(amount).into(),
			Strategy::Entries => self.unload_entries(amount),
			Strategy::CoinsAndEntries => self.coins_and_entries(amount),
		}
	}

	/// Coins that already sum to the amount: each one that fits what is left.
	fn exact_coins(&self, amount: u64) -> Option<Choice> {
		let mut left = amount;
		let mut chosen = Vec::new();
		for coin in &self.coins {
			let value = coin.record.exponent.value();
			if value <= left {
				left -= value;
				chosen.push(*coin);
			}
		}
		(left == 0).then(|| spend_whole(&chosen))
	}

	/// Coins split by the plan of [`plan_splits`], applied exactly as returned.
	///
	/// The plan names exponents, and the first coin of each in selection's
	/// order is split.
	///
	/// For example, coins of 32 and 4 cents pay 27 cents. The plan splits both, the 4
	/// into 1, 1 and 2, and the 32 into 8, 8 and 16. Paid from the largest piece down,
	/// 16 + 8 + 2 + 1 is the amount. The other 8 and 1 are change.
	fn split_coins(&self, amount: u64) -> Option<Choice> {
		if candidates_value(&self.coins) < amount {
			return None;
		}
		let counts: Vec<(Exponent, u32)> =
			self.coins.iter().map(|coin| (coin.record.exponent, 1)).collect();
		let plan = plan_splits(amount, &counts, self.facts.params)?;
		let (splits, whole) = assign_splits(&self.coins, plan);
		let payment = pay_from_pieces(&splits, &whole, amount)?;
		let inputs = splits.iter().map(|split| split.coin).chain(payment.whole_coins).collect();
		Some(Choice { inputs, splits, outputs: payment.outputs })
	}

	/// Entries unloaded into the fewest coins of the amount: the first ones in
	/// selection's order until they cover it.
	fn unload_entries(&self, amount: u64) -> Outcome {
		let mut sum = 0;
		let mut chosen = Vec::new();
		for entry in &self.entries {
			if sum >= amount {
				break;
			}
			sum += entry.record.exponent.value();
			chosen.push(entry.record);
		}
		if sum < amount {
			return Outcome::Uncovered;
		}
		if !self.has_tokens_to_unload(&chosen, amount) {
			return Outcome::ShortOfTokens;
		}
		let inputs = chosen.iter().map(|entry| entry.asset).collect();
		let outputs = denominations(amount, self.facts.params);
		Outcome::Selected(Choice { inputs, splits: Vec::new(), outputs })
	}

	/// Whether the free tokens cover the unloads of `entries` that deliver `owed`
	/// cents. As long as nobody knows how many are free, the answer is yes.
	fn has_tokens_to_unload(&self, entries: &[AssetRecord], owed: u64) -> bool {
		let UnloadLimits { free_tokens, target } = self.unload_limits;
		let unloads =
			divide_into_unloads(entries, owed, target, self.facts.view, self.facts.params);
		free_tokens.is_none_or(|free_tokens| unloads.len() <= free_tokens)
	}

	/// Every coin spent whole, which together fall short of the amount, and
	/// entries unloaded for the rest.
	fn coins_and_entries(&self, amount: u64) -> Outcome {
		let coin_value = candidates_value(&self.coins);
		if coin_value >= amount {
			return Outcome::Uncovered;
		}
		match self.unload_entries(amount - coin_value) {
			Outcome::Selected(unloaded) => {
				let mut choice = spend_whole(&self.coins);
				choice.inputs.extend(unloaded.inputs);
				choice.outputs.extend(unloaded.outputs);
				Outcome::Selected(choice)
			},
			failure => failure,
		}
	}
}

/// `coins`, each delivered as it is.
fn spend_whole(coins: &[Candidate]) -> Choice {
	Choice {
		inputs: coins.iter().map(|coin| coin.record.asset).collect(),
		splits: Vec::new(),
		outputs: coins.iter().map(|coin| coin.record.exponent).collect(),
	}
}

/// Chooses the coin for each split of `plan`, which was made for `coins` and names only
/// exponents. Returns the splits and the coins that no split consumes.
fn assign_splits(coins: &[Candidate], plan: Vec<Split>) -> (Vec<CoinSplit>, Vec<Candidate>) {
	let mut whole = coins.to_vec();
	let mut splits = Vec::new();
	for split in plan {
		let position = whole
			.iter()
			.position(|coin| coin.record.exponent == split.consume)
			.expect("a plan splits only coins that it was made for");
		splits
			.push(CoinSplit { coin: whole.remove(position).record.asset, produce: split.produce });
	}
	(splits, whole)
}

/// A coin that can pay after the splits: an output of one, or a whole coin.
struct Piece {
	exponent: Exponent,
	whole_coin: Option<Asset>,
}

/// How split outputs and whole coins pay an amount.
struct Payment {
	outputs: Vec<Exponent>,
	whole_coins: Vec<Asset>,
}

/// Pays `amount` with the largest pieces first, and with the outputs of
/// `splits` before `whole` coins of the same exponent.
fn pay_from_pieces(splits: &[CoinSplit], whole: &[Candidate], amount: u64) -> Option<Payment> {
	let mut left = amount;
	let mut payment = Payment { outputs: Vec::new(), whole_coins: Vec::new() };
	for piece in sort_pieces(splits, whole) {
		if piece.exponent.value() <= left {
			left -= piece.exponent.value();
			payment.outputs.push(piece.exponent);
			payment.whole_coins.extend(piece.whole_coin);
		}
	}
	(left == 0).then_some(payment)
}

/// Every piece, the largest first. The sort is stable, so of equal pieces the
/// split outputs come first, and whole coins keep selection's order.
fn sort_pieces(splits: &[CoinSplit], whole: &[Candidate]) -> Vec<Piece> {
	let produced = splits.iter().flat_map(|split| &split.produce);
	let produced = produced.map(|exponent| Piece { exponent: *exponent, whole_coin: None });
	let whole = whole
		.iter()
		.map(|coin| Piece { exponent: coin.record.exponent, whole_coin: Some(coin.record.asset) });
	let mut pieces: Vec<Piece> = produced.chain(whole).collect();
	pieces.sort_by_key(|piece| Reverse(piece.exponent));
	pieces
}
