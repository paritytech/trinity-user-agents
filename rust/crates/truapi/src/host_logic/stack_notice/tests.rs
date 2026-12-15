use super::*;
use crate::test_support::{TEST_STACK_PEOPLE, published_test_descriptor, stack_status};

fn quiet() -> StackStatus {
	stack_status(&published_test_descriptor(1, "first", TEST_STACK_PEOPLE), None)
}

fn chain_gave(role: &str) -> StackMismatch {
	StackMismatch::GenesisHash { role: role.to_owned(), named: [0xb1; 32], answered: [0xb9; 32] }
}

fn suffix_is(answered: &str) -> StackMismatch {
	StackMismatch::NetworkSuffix { named: "paseo".to_owned(), answered: answered.to_owned() }
}

fn dub_unattested() -> StackMismatch {
	StackMismatch::DubAttester { dub: "https://dub.test.invalid/".to_owned(), attester: [0xa7; 32] }
}

fn out_of_service(chains: &[&str]) -> StackNotice {
	StackNotice::ChainsOutOfService {
		chains: chains.iter().map(|&chain| chain.to_owned()).collect(),
	}
}

/// A host shows one notice at a time, so the state the user can least work
/// around comes first: a stack that shut down, then a pending restart, chains
/// out of service, the DUB out of service, a wrong suffix and a stale copy.
/// Every state is listed, so once the user closes the first the banner still
/// has the next. The chains out of service come in the descriptor's order.
#[test]
fn a_status_lists_its_states_most_serious_first() {
	let troubled = StackStatus {
		expired: true,
		restart_required: true,
		mismatches: vec![
			chain_gave("AssetHub"),
			chain_gave("People"),
			suffix_is("other"),
			dub_unattested(),
		],
		stale: true,
		..quiet()
	};

	assert_eq!(
		(
			notices(&troubled, StackNoticeAudience::Testers),
			notices(&quiet(), StackNoticeAudience::Testers)
		),
		(
			vec![
				StackNotice::Expired,
				StackNotice::RestartRequired,
				out_of_service(&["Hub Chain", "People Chain"]),
				StackNotice::DubOutOfService,
				StackNotice::Misconfigured,
				StackNotice::Stale,
			],
			vec![],
		)
	);
}

/// A user of a release build can do nothing about a stack that shut down,
/// chains or the DUB out of service, or a fault in the stack, so they see
/// only a pending restart and a stale copy, even under a state they do not
/// see. Testers see every state, since each tells them why the app fails.
#[test]
fn users_see_only_what_they_can_act_on() {
	let statuses = [
		StackStatus { expired: true, stale: true, ..quiet() },
		StackStatus { mismatches: vec![chain_gave("People")], ..quiet() },
		StackStatus { expired: true, restart_required: true, ..quiet() },
		StackStatus { mismatches: vec![suffix_is("other")], stale: true, ..quiet() },
		StackStatus { mismatches: vec![dub_unattested()], ..quiet() },
	];
	let seen = |audience| statuses.each_ref().map(|status| notices(status, audience));

	assert_eq!(
		(seen(StackNoticeAudience::Users), seen(StackNoticeAudience::Testers)),
		(
			[
				vec![StackNotice::Stale],
				vec![],
				vec![StackNotice::RestartRequired],
				vec![StackNotice::Stale],
				vec![],
			],
			[
				vec![StackNotice::Expired, StackNotice::Stale],
				vec![out_of_service(&["People Chain"])],
				vec![StackNotice::Expired, StackNotice::RestartRequired],
				vec![StackNotice::Misconfigured, StackNotice::Stale],
				vec![StackNotice::DubOutOfService],
			],
		)
	);
}

/// Each host shows the chains out of service in a sentence of its own, so the
/// core names them as users know them and no host keeps a table of roles. A
/// chain of a role the core has no name for, such as previewnet's
/// `Web3Storage`, still shows, under its role.
#[test]
fn chains_out_of_service_go_by_the_names_users_know() {
	let status = StackStatus {
		mismatches: ["Relay", "AssetHub", "People", "Bulletin", "Web3Storage"]
			.into_iter()
			.map(chain_gave)
			.collect(),
		..quiet()
	};

	assert_eq!(
		notices(&status, StackNoticeAudience::Testers),
		vec![out_of_service(&[
			"Relay Chain",
			"Hub Chain",
			"People Chain",
			"Bulletin Chain",
			"Web3Storage"
		])]
	);
}

/// The core reports a status whenever any part of it changes, such as the
/// outcome of the last fetch, and a chain behind a load balancer can come and
/// go, so the same notice comes back many times. Showing it again after the
/// user closed it would be noise, while a notice they have not seen still
/// shows.
#[test]
fn a_closed_notice_stays_closed_and_a_new_one_shows() {
	let tracker = StackNoticeTracker::new(StackNoticeAudience::Testers);
	let stale = StackStatus { stale: true, ..quiet() };

	let changes = [
		tracker.update(stale.clone()),
		tracker.update(stale.clone()),
		tracker.close(StackNotice::Stale),
		tracker.update(quiet()),
		tracker.update(stale),
		tracker.update(StackStatus { restart_required: true, ..quiet() }),
	];

	assert_eq!(
		changes,
		[
			StackNoticeChange::Show { notice: StackNotice::Stale },
			StackNoticeChange::Keep,
			StackNoticeChange::Hide,
			StackNoticeChange::Keep,
			StackNoticeChange::Keep,
			StackNoticeChange::Show { notice: StackNotice::RestartRequired },
		]
	);
}

/// A user who closes the notice asking for a restart still has to learn that
/// the copy the app runs on is stale, which the descriptor RFC asks a host to
/// report, so the banner moves on to it at once.
#[test]
fn closing_a_notice_shows_the_next_one() {
	let tracker = StackNoticeTracker::new(StackNoticeAudience::Users);

	let changes = [
		tracker.update(StackStatus { restart_required: true, stale: true, ..quiet() }),
		tracker.close(StackNotice::RestartRequired),
		tracker.close(StackNotice::Stale),
	];

	assert_eq!(
		changes,
		[
			StackNoticeChange::Show { notice: StackNotice::RestartRequired },
			StackNoticeChange::Show { notice: StackNotice::Stale },
			StackNoticeChange::Hide,
		]
	);
}

/// A host may call `update` on the core's thread and apply its answers on the
/// UI thread, so the user can close a banner the tracker has already replaced.
/// That closes what the user saw, and the replacement stays.
#[test]
fn closing_a_replaced_banner_closes_what_the_user_saw() {
	let tracker = StackNoticeTracker::new(StackNoticeAudience::Testers);

	let changes = [
		tracker.update(StackStatus { stale: true, ..quiet() }),
		tracker.update(StackStatus { restart_required: true, stale: true, ..quiet() }),
		tracker.close(StackNotice::Stale),
		tracker.update(StackStatus { stale: true, ..quiet() }),
	];

	assert_eq!(
		changes,
		[
			StackNoticeChange::Show { notice: StackNotice::Stale },
			StackNoticeChange::Show { notice: StackNotice::RestartRequired },
			StackNoticeChange::Show { notice: StackNotice::RestartRequired },
			StackNoticeChange::Hide,
		]
	);
}

/// Such a host can also apply a `Show` it queued before the user closed that
/// notice, so the closed notice is back on screen. Closing it again has to
/// hide it, or the banner stays until another notice replaces it.
#[test]
fn closing_a_notice_again_hides_it() {
	let tracker = StackNoticeTracker::new(StackNoticeAudience::Users);

	let changes = [
		tracker.update(StackStatus { stale: true, ..quiet() }),
		tracker.close(StackNotice::Stale),
		tracker.close(StackNotice::Stale),
	];

	assert_eq!(
		changes,
		[
			StackNoticeChange::Show { notice: StackNotice::Stale },
			StackNoticeChange::Hide,
			StackNoticeChange::Hide,
		]
	);
}

/// Another chain going out of service is news to the user, even after they
/// closed the notice for the first one.
#[test]
fn a_changed_list_of_chains_out_of_service_shows_again() {
	let tracker = StackNoticeTracker::new(StackNoticeAudience::Testers);
	let hub_chain = out_of_service(&["Hub Chain"]);

	let changes = [
		tracker.update(StackStatus { mismatches: vec![chain_gave("AssetHub")], ..quiet() }),
		tracker.close(hub_chain.clone()),
		tracker.update(StackStatus {
			mismatches: vec![chain_gave("AssetHub"), chain_gave("People")],
			..quiet()
		}),
	];

	assert_eq!(
		changes,
		[
			StackNoticeChange::Show { notice: hub_chain },
			StackNoticeChange::Hide,
			StackNoticeChange::Show { notice: out_of_service(&["Hub Chain", "People Chain"]) },
		]
	);
}

/// A host names its audience once, and its banner shows what that audience
/// sees: of a stack that has shut down on a stale copy, a user sees the stale
/// copy and a tester the shutdown.
#[test]
fn a_tracker_shows_what_its_audience_sees() {
	let shut_down = StackStatus { expired: true, stale: true, ..quiet() };

	assert_eq!(
		[StackNoticeAudience::Users, StackNoticeAudience::Testers]
			.map(|audience| StackNoticeTracker::new(audience).update(shut_down.clone())),
		[
			StackNoticeChange::Show { notice: StackNotice::Stale },
			StackNoticeChange::Show { notice: StackNotice::Expired },
		]
	);
}
