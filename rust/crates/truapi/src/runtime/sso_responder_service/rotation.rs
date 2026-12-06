//! A served pairing's standing, its key changes, and what the keys it
//! replaced are still told.
//!
//! A served change is recorded before the pairing host hears of it, and the
//! keys it replaced are disconnected right after the answer. From then on the
//! replaced keys get no service. The same change sent again gets the same
//! answer each time, so a pairing host whose answer was lost still completes
//! it, and any other change of them is refused as
//! [`RotateSessionError::Replaced`]. Their `Disconnected` is published again
//! before it expires, for as long as their pairing could still be served, so
//! a pairing host that was away still learns its keys were replaced.
//!
//! A refused change is recorded before the pairing host hears of it too, and
//! refused whenever it is delivered again, since the pairing host gave it up.

use core::{convert::Infallible, time::Duration};
use std::collections::HashSet;

use futures::{FutureExt, StreamExt, future::join};
use schnorrkel::{PublicKey, Signature};
use subxt_rpcs::RpcClient;
use tracing::warn;

use super::{
	PairedSsoPeer, ResponderExit, SsoResponderService, acknowledge_request,
	peers::{
		LivePeer, PairingEnd, PeerRecordsError, Replacement, RotationCheck, RotationRefusal,
		Standing,
	},
	publish_answer, publish_disconnected, statement_pages,
};
use crate::{
	host_internal::sso_messages::{
		IncomingSsoRequest, RemoteMessage, RemoteMessageData, Response, RotateSessionError,
		RotateSessionRequest, RotateSessionResponse, SsoResponseCode, v1,
	},
	host_logic::{product_account::SR25519_SIGNING_CONTEXT, session::SsoSessionInfo},
	runtime::{authority::AuthoritySession, sso_remote::DEFAULT_SSO_STATEMENT_EXPIRY_SECS},
	time::{RealTimer, Timer},
	unix_time::current_unix_secs,
};

/// How often the `Disconnected` of replaced keys is published again: well
/// before the last one expires.
pub const REPLACED_KEYS_RETOLD_AFTER_SECS: u64 = DEFAULT_SSO_STATEMENT_EXPIRY_SECS / 2;

/// Most changes of replaced keys refused per serve loop, so a copy cannot
/// make the signing host spend its allowance without bound. The change that
/// made the served keys is always answered.
const MAX_ANSWERED_CHANGES: usize = 64;

/// The refusal a pairing host gets when its change could not be recorded.
const NOT_RECORDED: &str = "the change could not be recorded";

/// The refusal a pairing host gets when its new keys got no statement
/// allowance.
const NO_ALLOWANCE: &str = "the new keys got no statement allowance";

/// One served pairing's standing, key changes and replaced keys, for its
/// serve loop.
pub struct ServedPairing<'serve> {
	responder: &'serve SsoResponderService,
	wallet_session: &'serve AuthoritySession,
	session: &'serve SsoSessionInfo,
	peer: &'serve LivePeer,
}

impl<'serve> ServedPairing<'serve> {
	/// The pairing `peer`, served on `session` under `wallet_session`.
	pub fn new(
		responder: &'serve SsoResponderService,
		wallet_session: &'serve AuthoritySession,
		session: &'serve SsoSessionInfo,
		peer: &'serve LivePeer,
	) -> Self {
		Self { responder, wallet_session, session, peer }
	}

	/// The exit that ends this serve loop when the pairing's keys are no
	/// longer served: revoked, replaced through another loop, or past their
	/// lifetime, which the pairing host is told.
	pub async fn standing_now(&self) -> Result<Option<ResponderExit>, PeerRecordsError> {
		let peer = self.peer.peer();
		let standing = self
			.responder
			.update_peers(self.wallet_session, |records, now| records.standing(peer, now))
			.await?;
		Ok(match standing {
			Standing::Serve(_) => None,
			Standing::Ended(PairingEnd::Expired) => {
				if let Err(reason) =
					publish_disconnected(&self.responder.services, self.session).await
				{
					warn!(%reason, "could not tell the pairing host its pairing expired");
				}
				Some(ResponderExit::Expired)
			},
			Standing::Ended(ended @ (PairingEnd::Revoked | PairingEnd::Replaced { .. })) => {
				Some(ended.into())
			},
		})
	}

	/// Stop serving the pairing's keys, for `ended`.
	pub async fn end(&self, ended: PairingEnd) -> Result<(), PeerRecordsError> {
		let peer = self.peer.peer();
		self.responder
			.update_peers(self.wallet_session, |records, _| records.retire(peer, ended))
			.await
	}

	/// Answer the change `request`, sent as `message_id` under statement
	/// request `request_id`, whose statement expires at `expires_at`. A
	/// served change ends this serve loop, which served keys that are now
	/// replaced.
	pub async fn rotate(
		&self,
		message_id: &str,
		request: &RotateSessionRequest,
		request_id: &str,
		expires_at: Option<u64>,
	) -> Result<Option<ResponderExit>, String> {
		let device = PairedSsoPeer {
			statement_account_id: request.statement_account_id,
			encryption_public_key: request.encryption_public_key,
		};
		let answer = self.move_to(device, request, request_id).await;
		let served = answer.is_ok();
		if !served {
			self.refuse_again(request_id, expires_at).await;
		}
		let services = &self.responder.services;
		publish_answer(services, self.session, &rotation_answer(message_id, answer)).await?;
		if !served {
			return Ok(None);
		}
		match publish_disconnected(services, self.session).await {
			Ok(()) => self.responder.replaced_keys_told(self.peer.peer(), current_unix_secs()),
			Err(reason) => warn!(%reason, "could not disconnect the replaced session keys"),
		}
		self.responder.forget_device_allowance(self.peer.peer()).await;
		Ok(Some(ResponderExit::Rekeyed { device }))
	}

	/// Refuse the change sent under `request_id` whenever it is delivered
	/// again, until its statement expires at `expires_at`.
	async fn refuse_again(&self, request_id: &str, expires_at: Option<u64>) {
		let old = self.peer.peer();
		if let Err(error) = self
			.responder
			.update_peers(self.wallet_session, |records, now| {
				let until = expires_at.unwrap_or(now + DEFAULT_SSO_STATEMENT_EXPIRY_SECS);
				records.refuse(old, request_id, until);
			})
			.await
		{
			warn!(%error, "could not record a refused session key change");
		}
	}

	/// Move the pairing to `device`, as `request` asks, once the new keys can
	/// post statements, and tell the host. The same change recorded before
	/// is answered again without being made again.
	async fn move_to(
		&self,
		device: PairedSsoPeer,
		request: &RotateSessionRequest,
		request_id: &str,
	) -> RotateSessionResponse {
		let old = self.peer.peer();
		if !signed_by_new_keys(old, request) {
			return Err(RotateSessionError::Rejected {
				reason: "the request is not signed by its new keys".to_string(),
			});
		}
		let check = self
			.responder
			.update_peers(self.wallet_session, |records, now| {
				records.check_rotation(old, device, request_id, now)
			})
			.await
			.map_err(|error| {
				warn!(%error, "could not check a session key change against the peer records");
				rejected(NOT_RECORDED)
			})?
			.map_err(refusal_answer)?;
		if check == RotationCheck::Recorded {
			return Ok(());
		}
		self.responder
			.allow_device(self.wallet_session, device)
			.await
			.map_err(|reason| {
				warn!(%reason, "new session keys got no statement allowance");
				rejected(NO_ALLOWANCE)
			})?;
		let rotated = self
			.responder
			.update_peers(self.wallet_session, |records, now| {
				let rotated = records.rotate(old, device, request_id, now);
				(rotated, records.is_live(device))
			})
			.await;
		let refusal = match rotated {
			Ok((Ok(_), _)) => None,
			Ok((Err(refusal), device_live)) => Some((refusal_answer(refusal), device_live)),
			Err(error) => {
				warn!(%error, "could not record a session key change");
				Some((rejected(NOT_RECORDED), false))
			},
		};
		if let Some((refusal, device_live)) = refusal {
			if !device_live {
				self.responder.forget_device_allowance(device).await;
			}
			return Err(refusal);
		}
		if let Some(observer) = self.responder.services.device_pairing_observer() {
			observer.device_rekeyed(old, device, current_unix_secs());
		}
		Ok(())
	}

	/// For as long as the serve loop runs, keep the keys this pairing
	/// replaced told they are disconnected, and answer the change that made
	/// these keys when it is sent again on the keys it replaced.
	pub async fn tell_replaced_keys(&self, rpc_client: &RpcClient) -> Infallible {
		let answering = async {
			if let Some(replacement) = self.peer.replaced() &&
				let Err(reason) = self.answer_on(replacement, rpc_client).await
			{
				warn!(%reason, "stopped answering on the replaced session keys");
			}
		};
		let retelling = async {
			loop {
				self.retell_replaced_keys().await;
				RealTimer.sleep(Duration::from_secs(REPLACED_KEYS_RETOLD_AFTER_SECS)).await;
			}
		};
		let (_, never) = join(answering, retelling.boxed()).await;
		never
	}

	/// Publish the `Disconnected` of every key this pairing replaced whose
	/// last one is due to expire.
	pub async fn retell_replaced_keys(&self) {
		let peer = self.peer.peer();
		let replaced = match self
			.responder
			.update_peers(self.wallet_session, |records, _| records.replaced_keys(peer))
			.await
		{
			Ok(replaced) => replaced,
			Err(error) => {
				warn!(%error, "could not read which session keys were replaced");
				return;
			},
		};
		for old in replaced {
			if !self.responder.replaced_keys_due(old, current_unix_secs()) {
				continue;
			}
			let told = match self.responder.wallet.sso_session(self.wallet_session, old) {
				Ok(session) => publish_disconnected(&self.responder.services, &session).await,
				Err(error) => Err(error.to_string()),
			};
			match told {
				Ok(()) => self.responder.replaced_keys_told(old, current_unix_secs()),
				Err(reason) => warn!(%reason, "could not tell replaced session keys again"),
			}
		}
	}

	async fn answer_on(
		&self,
		replacement: &Replacement,
		rpc_client: &RpcClient,
	) -> Result<(), String> {
		let services = &self.responder.services;
		let replaced = self
			.responder
			.wallet
			.sso_session(self.wallet_session, replacement.peer)
			.map_err(|error| error.to_string())?;
		let mut pages = Box::pin(statement_pages(services, rpc_client, &replaced).await?);
		let mut answered = HashSet::new();
		while let Some(page) = pages.next().await {
			for incoming in page? {
				self.answer_replaced(&replaced, replacement, &mut answered, incoming).await?;
			}
		}
		Ok(())
	}

	/// Answer `incoming`, sent on the `replaced` keys `replacement` replaced,
	/// once per statement: the same change to the same keys gets the same
	/// answer each time it is sent, any other change is refused as replaced,
	/// even under the same request id, and anything else gets no answer.
	pub async fn answer_replaced(
		&self,
		replaced: &SsoSessionInfo,
		replacement: &Replacement,
		answered: &mut HashSet<AnsweredChange>,
		incoming: IncomingSsoRequest,
	) -> Result<(), String> {
		let Some((message_id, request)) = requested_rotation(&incoming) else {
			return Ok(());
		};
		let peer = self.peer.peer();
		let same_change = incoming.request_id == replacement.request_id &&
			request.statement_account_id == peer.statement_account_id &&
			request.encryption_public_key == peer.encryption_public_key;
		let capped = !same_change && answered.len() >= MAX_ANSWERED_CHANGES;
		let statement = AnsweredChange {
			request_id: incoming.request_id.clone(),
			expires_at: incoming.expires_at_unix_secs,
			same_change,
		};
		if capped || !answered.insert(statement) {
			return Ok(());
		}
		let answer = if same_change { Ok(()) } else { Err(RotateSessionError::Replaced) };
		let services = &self.responder.services;
		acknowledge_request(
			services,
			replaced,
			incoming.request_id,
			SsoResponseCode::Success,
			"sso-responder replaced keys ack",
		)
		.await?;
		publish_answer(services, replaced, &rotation_answer(&message_id, answer)).await?;
		if same_change && let Err(reason) = publish_disconnected(services, replaced).await {
			warn!(%reason, "could not disconnect the replaced session keys");
		}
		Ok(())
	}
}

impl SsoResponderService {
	/// Let `device` post statements under this wallet's allowance before its
	/// pairing host is told it may: it is renewed from now on and registered
	/// for the current period. A browser signing host registers no
	/// allowances, so it refuses every key change.
	async fn allow_device(
		&self,
		wallet_session: &AuthoritySession,
		device: PairedSsoPeer,
	) -> Result<(), String> {
		#[cfg(test)]
		if let Some(allowed) = self
			.rotation_allowance_for_tests
			.lock()
			.expect("rotation allowance mutex poisoned")
			.clone()
		{
			return allowed;
		}
		self.register_device_allowance(wallet_session, device).await
	}

	#[cfg(not(target_arch = "wasm32"))]
	async fn register_device_allowance(
		&self,
		wallet_session: &AuthoritySession,
		device: PairedSsoPeer,
	) -> Result<(), String> {
		let target = crate::runtime::StatementRenewalTarget::Account {
			account_id: device.statement_account_id,
			label: format!("device:0x{}", hex::encode(device.statement_account_id)),
		};
		match self.wallet.register_statement_allowance(wallet_session, target).await {
			Ok(true) => Ok(()),
			Ok(false) => Err("the new keys could not get a statement allowance".to_string()),
			Err(error) => Err(error.to_string()),
		}
	}

	#[cfg(target_arch = "wasm32")]
	async fn register_device_allowance(
		&self,
		_wallet_session: &AuthoritySession,
		_device: PairedSsoPeer,
	) -> Result<(), String> {
		Err("this signing host cannot register statement allowances".to_string())
	}

	/// Stop renewing `device`'s statement allowance.
	#[cfg(not(target_arch = "wasm32"))]
	pub async fn forget_device_allowance(&self, device: PairedSsoPeer) {
		if let Err(error) = self
			.wallet
			.untrack_statement_renewal_account(&device.statement_account_id)
			.await
		{
			warn!(%error, "could not stop renewing a replaced device's allowance");
		}
	}

	/// Stop renewing `device`'s statement allowance, which a browser signing
	/// host never renews.
	#[cfg(target_arch = "wasm32")]
	pub async fn forget_device_allowance(&self, _device: PairedSsoPeer) {}
}

/// A change answered on replaced keys. A pairing host sends the same request
/// again in a new statement, with a later expiry, so this tells a resend from
/// the same statement delivered twice.
#[derive(PartialEq, Eq, Hash)]
pub struct AnsweredChange {
	request_id: String,
	expires_at: Option<u64>,
	same_change: bool,
}

/// The key change `incoming` asks for, with its message id. A statement
/// carrying a key change is answered as that change alone.
pub fn requested_rotation(incoming: &IncomingSsoRequest) -> Option<(String, RotateSessionRequest)> {
	incoming.messages.iter().find_map(|message| match &message.data {
		RemoteMessageData::V1(v1::RemoteMessage::RotateSessionRequest(request)) => {
			Some((message.message_id.clone(), request.clone()))
		},
		_ => None,
	})
}

/// The answer to a change the records refuse.
fn refusal_answer(refusal: RotationRefusal) -> RotateSessionError {
	match refusal {
		RotationRefusal::Replaced => RotateSessionError::Replaced,
		RotationRefusal::PairingEnded |
		RotationRefusal::NewKeysKnown |
		RotationRefusal::TooSoon |
		RotationRefusal::RefusedBefore => {
			RotateSessionError::Rejected { reason: refusal.to_string() }
		},
	}
}

/// A refusal sent to the pairing host for `reason`, one of this module's
/// fixed reasons, so no local error text leaves the device.
fn rejected(reason: &str) -> RotateSessionError {
	RotateSessionError::Rejected { reason: reason.to_string() }
}

/// Whether `request` is signed by the statement key it moves `old` to.
fn signed_by_new_keys(old: PairedSsoPeer, request: &RotateSessionRequest) -> bool {
	let payload = RotateSessionRequest::signed_payload(
		old.statement_account_id,
		request.statement_account_id,
		request.encryption_public_key,
	);
	let (Ok(signer), Ok(signature)) = (
		PublicKey::from_bytes(&request.statement_account_id),
		Signature::from_bytes(&request.signature),
	) else {
		return false;
	};
	signer.verify_simple(SR25519_SIGNING_CONTEXT, &payload, &signature).is_ok()
}

/// The answer to the change sent as `message_id`.
fn rotation_answer(message_id: &str, payload: RotateSessionResponse) -> RemoteMessage {
	RemoteMessage {
		message_id: format!("{message_id}:response"),
		data: RemoteMessageData::V1(v1::RemoteMessage::RotateSessionResponse(Response {
			responding_to: message_id.to_string(),
			payload,
		})),
	}
}

#[cfg(test)]
mod tests;
