use futures::FutureExt;

use super::*;

/// Every value `values` yields without waiting.
fn yielded_now(mut values: BoxStream<'static, &'static str>) -> Vec<&'static str> {
	core::iter::from_fn(|| values.next().now_or_never().flatten()).collect()
}

/// NFT recovery must scan again after a phone was inactive, even for a moment.
/// A subscriber that was busy during that moment must still see the change.
#[test]
fn a_subscriber_gets_the_current_value_and_then_every_change() {
	let reported = ReportedValue::new("unknown");
	let values = reported.subscribe();

	reported.report("inactive");
	reported.report("active");

	assert_eq!(reported.current(), "active");
	assert_eq!(yielded_now(values), ["unknown", "inactive", "active"]);
}

/// Hosts report the same value again on every launch and reconnect. That must
/// not restart any work.
#[test]
fn a_repeated_value_is_not_sent_again() {
	let reported = ReportedValue::new("active");
	let values = reported.subscribe();

	reported.report("active");

	assert_eq!(yielded_now(values), ["active"]);
}
