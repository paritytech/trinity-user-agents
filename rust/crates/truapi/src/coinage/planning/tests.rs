use super::*;
use crate::coinage::{
	PolicyValues, PrivacyPolicy,
	classification::WalletFacts,
	selection::{Forms, SelectRequest, SpendKind, Want, select},
	testing::{NOW, TestWallet, chain_params, observe_coin, peer_coin, present_coin, unused_quota},
};

fn select_spend(wallet: &TestWallet, amount: u64, to: Destination, forms: Forms) -> PlanInput {
	let request = SelectRequest {
		purse: PurseId::MAIN,
		want: Want::Amount(amount),
		forms,
		kind: SpendKind::User,
		may_take_held_back: false,
	};
	let (view, params, quota) = (wallet.view(), chain_params(), unused_quota(20));
	let facts = WalletFacts { view: &view, quota: Some(&quota), now: NOW, params: &params };
	let selection = select(facts, request).expect("covered");
	PlanInput::Spend { selection, to }
}

fn value_of(wallet: &TestWallet, assets: &[Asset]) -> u64 {
	let view = wallet.view();
	assets
		.iter()
		.filter_map(|asset| view.asset(asset))
		.map(|record| record.exponent.value())
		.sum()
}

fn output_value(output: &PlannedOutput) -> u64 {
	output.value.exponent().expect("only an import plans an unknown value").value()
}

fn outputs_value(planned: &PlannedTransaction) -> u64 {
	planned.outputs.iter().map(output_value).sum()
}

fn delivered(plan: &Plan) -> u64 {
	plan.transactions
		.iter()
		.flat_map(|planned| &planned.outputs)
		.filter_map(|output| output.value.delivered_exponent())
		.map(|exponent| exponent.value())
		.sum()
}

#[test]
fn every_split_and_transfer_conserves_value_and_delivers_the_amount() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(5);
	wallet.add_coin(2);
	let input = select_spend(&wallet, 27, Destination::Purse(PurseId(4)), Forms::Any);
	let plan = plan(&input, &wallet.view(), &chain_params());
	for planned in &plan.transactions {
		assert_eq!(outputs_value(planned), value_of(&wallet, &planned.inputs), "{planned:?}");
	}
	assert_eq!(delivered(&plan), 27);
	for output in plan.transactions.iter().flat_map(|planned| &planned.outputs) {
		let is_change = matches!(output.value, OutputValue::Change(_));
		let expected_purse = if is_change { PurseId::MAIN } else { PurseId(4) };
		assert_eq!(output.purse, expected_purse, "{output:?}");
	}
}

#[test]
fn an_export_hands_out_coins_already_in_shape_without_a_transaction() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let four = wallet.add_coin(2);
	wallet.add_coin(3);
	let input = select_spend(&wallet, 4, Destination::Export, Forms::Any);
	let plan = plan(&input, &wallet.view(), &chain_params());
	assert_eq!(plan.coins_exported_as_is, [four]);
	assert!(plan.transactions.is_empty());
}

#[test]
fn each_unload_group_needs_its_own_token_and_conserves_value() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	wallet.add_entry(4, 1);
	let input =
		select_spend(&wallet, 20, Destination::External(AccountId32([7; 32])), Forms::EntriesOnly);
	let plan = plan(&input, &wallet.view(), &chain_params());
	assert_eq!(plan.tokens_needed(), 2, "one per ring");
	assert_eq!(plan.transactions.len(), 2);
	let change: u64 = plan.transactions.iter().map(outputs_value).sum();
	assert_eq!(change, 32 - 20, "the surplus is reloaded as entries");
	for planned in &plan.transactions {
		assert_eq!(planned.call, Call::UnloadToExternal(AccountId32([7; 32])));
		for output in &planned.outputs {
			assert_eq!(output.kind, AssetKind::Entry);
			assert!(matches!(output.value, OutputValue::Change(_)), "{output:?}");
		}
	}
}

/// The chain creates at most 32 coins in one unload and refuses a call that asks
/// for more. The payee would then hold keys to coins that never appear. The
/// rescue of an expiring ring plans its unload the same way.
#[test]
fn an_unload_into_more_than_32_coins_is_split() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let params = chain_params();
	let largest = params.largest_exponent();
	let entries: Vec<Asset> = (0..40).map(|_| wallet.add_entry(largest.get(), 0)).collect();
	let value = 40 * largest.value();
	let outputs = denominations(value - 1, &params);
	let selection = Selection::of_whole_assets(PurseId::MAIN, entries.clone(), outputs);
	let input = PlanInput::Spend { selection, to: Destination::Export };

	let plan = plan(&input, &wallet.view(), &params);

	assert_eq!(plan.tokens_needed(), 3);
	for planned in &plan.transactions {
		assert!(planned.outputs.len() <= params.max_split_outputs() as usize);
		assert_eq!(outputs_value(planned), value_of(&wallet, &planned.inputs));
	}
	assert_eq!(delivered(&plan), value - 1);
	let unloaded: Vec<Asset> =
		plan.transactions.iter().flat_map(|planned| planned.inputs.clone()).collect();
	assert_eq!(unloaded, entries);
}

#[test]
fn a_top_up_is_cut_at_the_per_load_cap() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let input =
		PlanInput::TopUp { from: AccountId32([3; 32]), amount: (1 << 12) - 1, into: PurseId::MAIN };
	let plan = plan(&input, &wallet.view(), &chain_params());
	let sizes: Vec<usize> = plan.transactions.iter().map(|planned| planned.outputs.len()).collect();
	assert_eq!(sizes, [10, 2], "twelve entries, ten per load");
	assert_eq!(plan.transactions.iter().map(outputs_value).sum::<u64>(), (1 << 12) - 1);
}

#[test]
fn a_recycle_turns_each_coin_into_an_entry_of_its_value() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = wallet.add_coin(6);
	let plan = plan(
		&PlanInput::Recycle { coins: vec![coin], into: PurseId(2) },
		&wallet.view(),
		&chain_params(),
	);
	let output = PlannedOutput {
		kind: AssetKind::Entry,
		purse: PurseId(2),
		value: OutputValue::Delivered(Exponent::new(6).unwrap()),
	};
	let recycling =
		PlannedTransaction { call: Call::Recycle, inputs: vec![coin], outputs: vec![output] };
	assert_eq!(plan.transactions, [recycling]);
}

/// A policy can hide that two purses belong together. The recycler breaks the link that a
/// transfer from one to the other would show.
#[test]
fn a_move_to_another_purse_goes_through_the_recycler_when_the_policy_asks_for_it() {
	let fastest = PrivacyPolicy::fastest();
	let calls = |move_through_recycler, to| {
		let values = PolicyValues { move_through_recycler, ..fastest.values().clone() };
		let wallet = TestWallet::new(PrivacyPolicy::new(values).unwrap());
		wallet.add_coin(3);
		let input = select_spend(&wallet, 8, to, Forms::Any);
		let plan = plan(&input, &wallet.view(), &chain_params());
		plan.transactions.iter().map(|planned| planned.call).collect::<Vec<Call>>()
	};
	let other_purse = Destination::Purse(PurseId(4));
	let same_purse = Destination::Purse(PurseId::MAIN);

	assert_eq!(calls(true, other_purse), [Call::Recycle]);
	assert_eq!(calls(true, same_purse), [Call::Transfer]);
	assert_eq!(calls(false, other_purse), [Call::Transfer]);
}

/// The payer names no amount for a coin, and a wrong one would show in the balance. So a
/// coin that no block has shown yet has no denomination, and never a guessed one.
#[test]
fn the_output_of_an_import_has_the_denomination_that_the_chain_shows() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let (seen, unseen) = (peer_coin(1), peer_coin(2));
	observe_coin(&wallet.db, Asset::PeerCoin(seen.account()), present_coin(6, 0, None), NOW);
	let input = PlanInput::Import { coins: vec![seen, unseen], into: PurseId(2) };

	let plan = plan(&input, &wallet.view(), &chain_params());

	let outputs = plan.transactions.iter().flat_map(|planned| &planned.outputs);
	let values: Vec<OutputValue> = outputs.map(|output| output.value).collect();
	let expected =
		[OutputValue::ClaimedFromPeer(Exponent::new(6)), OutputValue::ClaimedFromPeer(None)];
	assert_eq!(values, expected);
}
