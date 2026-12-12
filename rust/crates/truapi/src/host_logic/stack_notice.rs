//! What a host tells the user about the stack the core runs.
//!
//! A host keeps one banner for it and asks a [`StackNoticeTracker`], status by
//! status, what that banner shows, so every host shows the same notices.

use std::sync::Mutex;

use truapi::latest::ChainIdentifier;

use crate::stack::{StackMismatch, StackStatus};

/// Decides, status by status, what a host's stack banner shows its audience.
///
/// The banner shows the most serious state of the latest status that its
/// audience sees and the user has not closed. The core reports a status
/// whenever any part of it changes, so the same notice often comes back, and
/// the banner then stays as it is. A notice the user closed stays hidden for as
/// long as the tracker lives. A host keeps one tracker for the whole process,
/// so a runtime built again does not bring the notice back.
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Object))]
pub struct StackNoticeTracker {
	audience: StackNoticeAudience,
	state: Mutex<TrackerState>,
}

#[derive(Default)]
struct TrackerState {
	/// The states of the latest status the audience sees, the most serious
	/// first.
	seen: Vec<StackNotice>,
	/// What the banner shows after the last change the tracker answered.
	shown: Option<StackNotice>,
	closed: Vec<StackNotice>,
}

impl TrackerState {
	fn next(&self) -> Option<StackNotice> {
		self.seen.iter().find(|notice| !self.closed.contains(notice)).cloned()
	}

	fn show(&mut self, next: Option<StackNotice>) -> StackNoticeChange {
		self.shown = next.clone();
		match next {
			Some(notice) => StackNoticeChange::Show { notice },
			None => StackNoticeChange::Hide,
		}
	}
}

#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
impl StackNoticeTracker {
	/// A tracker for a banner `audience` sees.
	#[cfg_attr(not(target_arch = "wasm32"), uniffi::constructor)]
	pub fn new(audience: StackNoticeAudience) -> Self {
		Self { audience, state: Mutex::default() }
	}

	/// What the banner does for `status`, the latest the core reported.
	#[must_use]
	pub fn update(&self, status: StackStatus) -> StackNoticeChange {
		let mut state = self.state.lock().expect("stack notice tracker mutex poisoned");
		state.seen = notices(&status, self.audience);
		let next = state.next();
		if next == state.shown {
			return StackNoticeChange::Keep;
		}
		state.show(next)
	}

	/// What the banner does once the user closed it while it showed `notice`.
	///
	/// `notice` stays hidden until the tracker is dropped. The answer is the
	/// next state the audience sees, or [`Hide`](StackNoticeChange::Hide),
	/// never [`Keep`](StackNoticeChange::Keep). A host that applies answers on a
	/// different thread from the one it calls [`update`](Self::update) on can put
	/// a closed notice back on screen from an answer it queued earlier. Closing
	/// it again then hides it or shows the next state.
	#[must_use]
	pub fn close(&self, notice: StackNotice) -> StackNoticeChange {
		let mut state = self.state.lock().expect("stack notice tracker mutex poisoned");
		state.closed.push(notice);
		let next = state.next();
		state.show(next)
	}
}

/// What a host does with its stack banner after a call to its
/// [`StackNoticeTracker`].
#[cfg_attr(test, derive(Debug, PartialEq))]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum StackNoticeChange {
	/// Show this notice in place of any the banner shows.
	Show {
		/// What to tell the user.
		notice: StackNotice,
	},
	/// Hide the banner.
	Hide,
	/// Leave the banner as it is.
	Keep,
}

/// What a host tells the user about the stack it runs, in a
/// [`StackNoticeChange::Show`].
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum StackNotice {
	/// The stack has shut down, as [`StackStatus::expired`] says.
	Expired,
	/// The core stored a newer copy it runs from its next start, as
	/// [`StackStatus::restart_required`] says.
	RestartRequired,
	/// These chains answered with a different genesis hash from the
	/// descriptor's, so the core refused them and the host shows them as out of
	/// service.
	ChainsOutOfService {
		/// Their names as users know them, in the descriptor's order: Relay
		/// Chain, Hub Chain, People Chain or Bulletin Chain, or the role itself
		/// for a chain of any other role.
		chains: Vec<String>,
	},
	/// The DUB's attester holds no attestations on People, as
	/// [`StackMismatch::DubAttester`] says, so the host shows the DUB as out of
	/// service. People refuses the usernames it attests until its operator
	/// attests it again.
	DubOutOfService,
	/// People's `NetworkSuffix` is not the stack's TLD, as
	/// [`StackMismatch::NetworkSuffix`] says. Only the stack's operator can fix
	/// that.
	Misconfigured,
	/// The newest copy is past `validUntil`, as [`StackStatus::stale`] says.
	/// The stack keeps running.
	Stale,
}

/// Who a host shows stack notices to, which decides what a
/// [`StackNoticeTracker`] shows.
#[derive(Clone, Copy)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum StackNoticeAudience {
	/// People using a release build. They see a copy that waits for the next
	/// start and a stale copy, and none of the states that only the stack's
	/// operator can change.
	Users,
	/// People testing a build on a test network. They see every state, since
	/// the ones only the stack's operator can change explain why the app fails.
	Testers,
}

impl StackNoticeAudience {
	fn sees(self, notice: &StackNotice) -> bool {
		match (self, notice) {
			(Self::Testers, _) => true,
			(Self::Users, StackNotice::RestartRequired | StackNotice::Stale) => true,
			(
				Self::Users,
				StackNotice::Expired |
				StackNotice::ChainsOutOfService { .. } |
				StackNotice::DubOutOfService |
				StackNotice::Misconfigured,
			) => false,
		}
	}
}

/// The states of `status` that `audience` sees, the most serious first: a
/// stack that has shut down, then a copy that waits for the next start, chains
/// out of service, the DUB out of service, a fault in the stack and a stale
/// copy. A failed or refused fetch shows only once the copy the core keeps goes
/// stale.
fn notices(status: &StackStatus, audience: StackNoticeAudience) -> Vec<StackNotice> {
	let chains: Vec<String> = status
		.mismatches
		.iter()
		.filter_map(|mismatch| match mismatch {
			StackMismatch::GenesisHash { role, .. } => Some(chain_name(role).to_owned()),
			StackMismatch::NetworkSuffix { .. } | StackMismatch::DubAttester { .. } => None,
		})
		.collect();
	let lists = |kind: fn(&StackMismatch) -> bool| status.mismatches.iter().any(kind);
	let dub_out_of_service =
		lists(|mismatch| matches!(mismatch, StackMismatch::DubAttester { .. }));
	let misconfigured = lists(|mismatch| matches!(mismatch, StackMismatch::NetworkSuffix { .. }));
	[
		status.expired.then_some(StackNotice::Expired),
		status.restart_required.then_some(StackNotice::RestartRequired),
		(!chains.is_empty()).then_some(StackNotice::ChainsOutOfService { chains }),
		dub_out_of_service.then_some(StackNotice::DubOutOfService),
		misconfigured.then_some(StackNotice::Misconfigured),
		status.stale.then_some(StackNotice::Stale),
	]
	.into_iter()
	.flatten()
	.filter(|notice| audience.sees(notice))
	.collect()
}

/// The name users know the chain of `role` by. The apps' chain status screens
/// use the same names for Hub Chain, People Chain and Bulletin Chain.
fn chain_name(role: &str) -> &str {
	use core::str::FromStr;

	let Ok(chain) = ChainIdentifier::from_str(role) else {
		return role;
	};
	match chain {
		ChainIdentifier::Relay => "Relay Chain",
		ChainIdentifier::AssetHub => "Hub Chain",
		ChainIdentifier::People => "People Chain",
		ChainIdentifier::Bulletin => "Bulletin Chain",
	}
}

#[cfg(test)]
mod tests;
