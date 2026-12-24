use futures::StreamExt;

use super::*;

fn tag(byte: u8) -> PendingSubmissionWaitTag {
	PendingSubmissionWaitTag(vec![byte])
}

/// A tag names something within its domain only, so another domain's
/// worker must not wake for it.
#[test]
fn a_tag_reaches_only_the_listeners_of_its_domain() {
	let signals = WaitTagSignals::default();
	let mut nft = signals.subscribe(DomainId::new("nft"));
	let mut pgas = signals.subscribe(DomainId::new("pgas"));

	signals.fire(&DomainId::new("nft"), &tag(1));
	drop(signals);

	assert_eq!(futures::executor::block_on(nft.next()), Some(tag(1)));
	assert_eq!(futures::executor::block_on(pgas.next()), None);
}

/// Two tags wake different transactions, so the second must not replace
/// the first while the worker is busy.
#[test]
fn tags_fired_before_the_listener_reads_queue_in_order() {
	let signals = WaitTagSignals::default();
	let nft = signals.subscribe(DomainId::new("nft"));

	signals.fire(&DomainId::new("nft"), &tag(1));
	signals.fire(&DomainId::new("nft"), &tag(2));
	drop(signals);

	let fired: Vec<PendingSubmissionWaitTag> = futures::executor::block_on(nft.collect());
	assert_eq!(fired, vec![tag(1), tag(2)]);
}
