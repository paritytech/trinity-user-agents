//! The paired hosts one caller is serving.

use core::future::Future;
use std::collections::HashMap;

use futures::{
	FutureExt, StreamExt,
	future::{AbortHandle, Abortable, BoxFuture},
	stream::FuturesUnordered,
};

use super::paired_host::PairedHost;
use crate::platform::PairedSsoPeer;

/// Why a paired host is no longer served.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServingEnd {
	/// The paired host ended the session.
	PeerDisconnected,
	/// Its session cannot be served under the active wallet.
	CannotServe,
}

/// The hosts being served, each until its serving ends or it is stopped.
#[derive(Default)]
pub struct ServedHosts<'a> {
	hosts: FuturesUnordered<Abortable<BoxFuture<'a, (PairedSsoPeer, ServingEnd)>>>,
	stops: HashMap<PairedSsoPeer, AbortHandle>,
}

impl<'a> ServedHosts<'a> {
	/// Serve `peer` with `serve_host`, unless it is served already.
	///
	/// A host whose serving ended is not served again while it stays paired.
	pub fn start<Served>(&mut self, peer: PairedSsoPeer, serve_host: impl Fn(PairedSsoPeer) -> Served)
	where
		Served: Future<Output = ServingEnd> + Send + 'a,
	{
		self.stops.entry(peer).or_insert_with(|| {
			let (stop, registration) = AbortHandle::new_pair();
			let serving = serve_host(peer).map(move |end| (peer, end));
			self.hosts.push(Abortable::new(serving.boxed(), registration));
			stop
		});
	}

	/// Stop serving every host that is not in `paired`.
	pub fn keep_only(&mut self, paired: &[PairedHost]) {
		self.stops.retain(|peer, stop| {
			let kept = paired.iter().any(|host| host.peer == *peer);
			if !kept {
				stop.abort();
			}
			kept
		});
	}

	/// The next host whose serving ended without being stopped, and why.
	///
	/// Waits for as long as no serving ends.
	pub async fn next_ended(&mut self) -> (PairedSsoPeer, ServingEnd) {
		loop {
			match self.hosts.next().await {
				Some(Ok(ended)) => return ended,
				Some(Err(_stopped)) => {},
				None => futures::future::pending().await,
			}
		}
	}
}
