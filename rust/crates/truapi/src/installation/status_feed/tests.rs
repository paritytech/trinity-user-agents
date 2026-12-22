use futures::FutureExt;

use super::*;

const INACTIVE: InstallationStatus = InstallationStatus::Inactive { active: None };

/// Everything `statuses` yields without waiting.
fn yielded_now(statuses: BoxStream<'static, InstallationStatus>) -> Vec<InstallationStatus> {
	let mut statuses = statuses;
	core::iter::from_fn(|| statuses.next().now_or_never().flatten()).collect()
}

/// A phone that is inactive for a moment has to scan again, so a reader that
/// was busy meanwhile must still see that it was.
#[test]
fn a_subscriber_sees_the_current_status_and_then_every_change() {
	let feed = InstallationStatusFeed::new(InstallationStatus::Unknown);
	let statuses = feed.subscribe();

	feed.report(INACTIVE);
	feed.report(InstallationStatus::Active);

	assert_eq!(feed.current(), InstallationStatus::Active);
	assert_eq!(
		yielded_now(statuses),
		[InstallationStatus::Unknown, INACTIVE, InstallationStatus::Active]
	);
}

/// Hosts report the status again on every launch and reconnect. A repeat
/// restarts nothing.
#[test]
fn a_repeated_status_is_not_passed_on() {
	let feed = InstallationStatusFeed::new(InstallationStatus::Active);
	let statuses = feed.subscribe();

	feed.report(InstallationStatus::Active);

	assert_eq!(yielded_now(statuses), [InstallationStatus::Active]);
}
