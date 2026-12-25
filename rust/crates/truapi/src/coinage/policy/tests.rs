use super::*;
use crate::coinage::{
	params::validate,
	testing::{
		PEOPLE_EXTENSION_VERSION, chain_config, chain_params, instance_record, people_metadata,
	},
};

/// The policy of `preset` with the values both shipped wallets bundle.
fn bundled_policy(preset: PrivacyPreset) -> PrivacyPolicy {
	preset.policy(&PrivacyThresholds::default())
}

fn params_with_cutoff(maximum_age: u16) -> ChainParams {
	validate(
		&people_metadata(),
		Some(&instance_record()),
		Some(maximum_age),
		PEOPLE_EXTENSION_VERSION,
		chain_config(),
	)
	.unwrap()
}

/// The presets are built without the constructor's checks, so a preset with a
/// wrong value would be the one policy that nobody checks.
#[test]
fn the_constructor_accepts_the_values_of_every_preset() {
	for preset in [PrivacyPreset::Fastest, PrivacyPreset::Balanced, PrivacyPreset::MostPrivate] {
		let policy = bundled_policy(preset);
		assert_eq!(PrivacyPolicy::new(policy.values().clone()), Ok(policy));
	}
}

/// The values of *Balanced*, which each test changes in one field.
fn balanced_values() -> PolicyValues {
	bundled_policy(PrivacyPreset::Balanced).values().clone()
}

#[test]
fn a_policy_that_no_component_could_apply_cannot_be_built() {
	let no_rule = PolicyValues { ready_when: Vec::new(), ..balanced_values() };
	assert_eq!(PrivacyPolicy::new(no_rule), Err(PolicyError::NoReadyRule));
	let share = PolicyValues { max_unavailable_share: 101, ..balanced_values() };
	assert_eq!(PrivacyPolicy::new(share), Err(PolicyError::PercentAbove100(101)));
	let ring = PolicyValues { ready_when: vec![ReadyRule::RingFill(102)], ..balanced_values() };
	assert_eq!(PrivacyPolicy::new(ring), Err(PolicyError::PercentAbove100(102)));
	let divisor =
		PolicyValues { recycle_at: RecycleAge::CutoffDividedBy(0), ..balanced_values() };
	assert_eq!(PrivacyPolicy::new(divisor), Err(PolicyError::ZeroDivisor));
}

/// The thresholds come from a remote configuration, and a preset takes them
/// without another check.
#[test]
fn thresholds_above_a_full_ring_cannot_be_built() {
	let minutes = Duration::from_mins(10);
	assert_eq!(ReadinessThresholds::new(101, minutes, 8), Err(PolicyError::PercentAbove100(101)));
	assert!(ReadinessThresholds::new(100, minutes, 8).is_ok(), "a full ring is a legal fill");
}

#[test]
fn the_recycle_age_never_passes_the_age_cutoff() {
	let params = chain_params();
	assert_eq!(params.age_cutoff(), 14);
	let age = |policy: PrivacyPolicy| policy.recycle_age(&params);
	assert_eq!(age(PrivacyPolicy::fastest()), 14);
	assert_eq!(age(bundled_policy(PrivacyPreset::Balanced)), 4);
	assert_eq!(age(bundled_policy(PrivacyPreset::MostPrivate)), 1);
	let late = PolicyValues { recycle_at: RecycleAge::Age(40), ..balanced_values() };
	assert_eq!(age(PrivacyPolicy::new(late).unwrap()), 14);
}

#[test]
fn a_lower_cutoff_takes_effect_without_a_stored_change() {
	let params = params_with_cutoff(4);
	assert_eq!(params.age_cutoff(), 2);
	assert_eq!(PrivacyPolicy::fastest().recycle_age(&params), 2);
	assert_eq!(bundled_policy(PrivacyPreset::Balanced).recycle_age(&params), 1);
}

/// The first moment one of the rules of `preset` makes an entry ready, in a ring
/// of 767 with `included` members of which `unloaded` are gone.
fn shortest_waiting_time(
	preset: PrivacyPreset,
	included: u32,
	unloaded: Option<u32>,
) -> Option<Duration> {
	let ring = RingOccupancy { size: 767, included, unloaded };
	bundled_policy(preset)
		.values()
		.ready_when
		.iter()
		.filter_map(|rule| rule.waiting_time(&ring))
		.min()
}

/// Both shipped wallets wait `10 minutes * 8 / unclaimed` on *Balanced* and
/// `10 minutes * 16 / unclaimed` on *Most private*. With other minutes the same
/// money would stay in "Clearing" for a different time than it does today.
#[test]
fn readiness_gives_the_minutes_both_apps_give() {
	use PrivacyPreset::{Balanced, Fastest, MostPrivate};
	let minutes = Duration::from_mins;

	assert_eq!(shortest_waiting_time(Balanced, 8, Some(0)), Some(minutes(10)));
	assert_eq!(shortest_waiting_time(MostPrivate, 8, Some(0)), Some(minutes(20)));
	assert_eq!(shortest_waiting_time(Balanced, 32, Some(0)), Some(minutes(10) / 4));
	assert_eq!(
		shortest_waiting_time(MostPrivate, 40, Some(8)),
		Some(minutes(5)),
		"8 of the 40 members do not count"
	);
	assert_eq!(shortest_waiting_time(Fastest, 1, None), Some(Duration::ZERO));
}

/// When every other entry of the ring is unloaded, an observer can link the last
/// one to its owner. Both shipped wallets still let time alone make it ready.
#[test]
fn the_last_unclaimed_member_of_a_ring_becomes_ready_by_time_alone() {
	let last_member = shortest_waiting_time(PrivacyPreset::Balanced, 100, Some(99));

	assert_eq!(last_member, Some(Duration::from_mins(80)));
}

/// 20 percent of 767 is 153.4, so 154 members are needed, and 90 percent is
/// 690.3. The fill counts included members, unloaded or not.
#[test]
fn a_filled_ring_makes_an_entry_ready_at_once() {
	use PrivacyPreset::{Balanced, MostPrivate};

	assert_eq!(shortest_waiting_time(Balanced, 153, None), None);
	assert_eq!(shortest_waiting_time(Balanced, 154, None), Some(Duration::ZERO));
	assert_eq!(shortest_waiting_time(MostPrivate, 690, None), None);
	assert_eq!(shortest_waiting_time(MostPrivate, 691, Some(691)), Some(Duration::ZERO));
}

/// A ring without unclaimed members has nothing to divide the time by, and a
/// failed read of the count must not pass for an empty ring.
#[test]
fn time_alone_makes_nothing_ready_without_a_known_unclaimed_member() {
	assert_eq!(shortest_waiting_time(PrivacyPreset::Balanced, 100, None), None);
	assert_eq!(shortest_waiting_time(PrivacyPreset::Balanced, 100, Some(100)), None);
	assert_eq!(shortest_waiting_time(PrivacyPreset::Balanced, 100, Some(101)), None);
}

/// The wallets take the values from their remote configuration, and only the
/// setting they are for may change.
#[test]
fn a_preset_takes_its_own_readiness_values() {
	let replaced = ReadinessThresholds::new(30, Duration::from_mins(5), 4).unwrap();
	let thresholds = PrivacyThresholds { balanced: replaced, ..PrivacyThresholds::default() };

	let balanced = PrivacyPreset::Balanced.policy(&thresholds);
	let most_private = PrivacyPreset::MostPrivate.policy(&thresholds);

	let shared_time = ReadyRule::SharedTime { time: Duration::from_mins(5), members: 4 };
	assert_eq!(balanced.values().ready_when, [ReadyRule::RingFill(30), shared_time]);
	assert_eq!(most_private, bundled_policy(PrivacyPreset::MostPrivate));
}

#[test]
fn each_initiator_reads_its_own_setting() {
	let policy = PrivacyPolicy::fastest();
	assert_eq!(policy.held_back_spend(Initiator::User), HeldBackSpend::AfterConfirmation);
	assert_eq!(policy.held_back_spend(Initiator::Product), HeldBackSpend::Always);
}

/// Someone who chose the most privacy must not lose it to a product, so a product
/// cannot even ask for value that is still gaining privacy.
#[test]
fn nobody_spends_held_back_value_on_most_private() {
	let policy = bundled_policy(PrivacyPreset::MostPrivate);
	assert_eq!(policy.held_back_spend(Initiator::User), HeldBackSpend::Never);
	assert_eq!(policy.held_back_spend(Initiator::Product), HeldBackSpend::Never);
}
