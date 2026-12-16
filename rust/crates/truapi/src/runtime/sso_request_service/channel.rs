//! SSO statement-store channel to the paired remote signing host.

use std::sync::{
	Arc,
	atomic::{AtomicBool, Ordering},
};

use super::{
	super::{
		sso_remote::{
			CancelError, PeerDisconnect, RemoteResponseWait, SSO_LOCAL_DISCONNECT_REASON,
			SsoRemoteResponseError, SsoSessionKey, fresh_statement_expiry, reply_matcher,
			sso_message_id, statement_subscription_stream, subscribe_statement_topic,
			wait_for_sso_remote_response,
		},
		statement_store_rpc::{
			self, StatementStoreRpc, StatementStoreRpcClientError, StatementSubmitError,
		},
	},
	SsoRequestService,
};
use crate::{
	chain_runtime::{retry_while_halted, says_chain_halted},
	host_internal::{
		sso_messages::{
			RemoteMessage, RemoteMessageData, RotateSessionRequest, RotateSessionResponse,
			SsoSessionStatement, Withdrawal, build_outgoing_request_statement,
			decode_sso_session_statement, v1,
		},
		sso_wire::SsoRequest,
	},
	host_logic::{
		session::{SessionInfo, SsoSessionInfo},
		statement_store::parse_new_statements_result,
	},
	time::RealTimer,
};

use futures::{
	FutureExt,
	future::{AbortHandle, Abortable, Either, select},
};
use tracing::{debug, instrument, warn};
use truapi::{CallContext, CancellationReason, CancellationToken};

/// Active peer-disconnect watcher for one SSO session; aborts on drop.
pub struct SsoDisconnectMonitor {
	key: SsoSessionKey,
	abort: AbortHandle,
}

impl Drop for SsoDisconnectMonitor {
	fn drop(&mut self) {
		self.abort.abort();
	}
}

struct RequestWithdrawal<'a> {
	service: &'a SsoRequestService,
	session: &'a SsoSessionInfo,
	message_id: &'a str,
	call: &'a CallContext,
	submitting: &'a AtomicBool,
	armed: bool,
}

impl Drop for RequestWithdrawal<'_> {
	fn drop(&mut self) {
		if self.armed &&
			self.call.cancel().reason() == Some(CancellationReason::Cancelled) &&
			self.submitting.load(Ordering::Acquire) &&
			SsoSessionKey::from_session(self.session).matches(&self.service.session_state)
		{
			self.service.withdraw_request(self.session, self.message_id);
		}
	}
}

/// Watch the session's topics for a peer disconnect statement, replacing
/// any monitor for a different session. No-op when one is already running
/// for this session.
pub fn start_disconnect_monitor(service: &SsoRequestService, session: &SessionInfo) {
	let Some(sso) = session.sso.clone() else {
		return;
	};
	let key = SsoSessionKey::from_session(&sso);

	let (registration, spawner, previous) = {
		let _selection = service.selection.lock().expect("session selection mutex poisoned");
		if !service.current_sso_session_matches(key) {
			return;
		}
		let mut current = service
			.disconnect_monitor
			.lock()
			.expect("SSO disconnect monitor mutex poisoned");
		if current.as_ref().is_some_and(|active| active.key == key) {
			return;
		}
		let (abort, registration) = AbortHandle::new_pair();
		let previous = current.replace(SsoDisconnectMonitor { key, abort });
		(registration, service.spawner.clone(), previous)
	};
	drop(previous);

	let statement_store = service.statement_store.clone();
	let service = service.weak_self.clone();
	let future = async move {
		let result = wait_for_sso_peer_disconnect(statement_store, sso).await;
		let Some(service) = service.upgrade() else {
			return;
		};
		{
			let mut active = service
				.disconnect_monitor
				.lock()
				.expect("SSO disconnect monitor mutex poisoned");
			if active.as_ref().is_some_and(|active| active.key == key) {
				*active = None;
			}
		}
		match result {
			Ok(()) => {
				service.handle_signing_host_disconnected(key).await;
			},
			Err(reason) => {
				warn!(%reason, "SSO peer disconnect monitor stopped");
			},
		}
	};
	spawner.spawn(Abortable::new(future, registration).map(|_| ()));
}

/// Detach channel state while session selection is locked.
pub fn detach_session_channel(service: &SsoRequestService) -> Option<SsoDisconnectMonitor> {
	*service.newest_request.lock().expect("newest request mutex poisoned") = None;
	service
		.disconnect_monitor
		.lock()
		.expect("SSO disconnect monitor mutex poisoned")
		.take()
}

/// Wake detached channel work after releasing the lifecycle lock.
pub fn stop_session_channel(
	service: &SsoRequestService,
	session: Option<&SessionInfo>,
	monitor: Option<SsoDisconnectMonitor>,
) {
	drop(monitor);
	if let Some(sso) = session.and_then(|session| session.sso.as_ref()) {
		service.session_disconnects.notify(sso, SSO_LOCAL_DISCONNECT_REASON);
	}
}

/// Best-effort `Disconnected` notification to the SSO peer.
#[instrument(skip_all, fields(runtime.method = "sso.disconnect.submit"))]
pub async fn submit_disconnected_message(
	service: &SsoRequestService,
	session: &SessionInfo,
) -> Result<(), String> {
	let sso = session.sso.as_ref().ok_or_else(|| "No SSO session state".to_string())?;
	let message_id = sso_message_id();
	let message = RemoteMessage {
		message_id: message_id.clone(),
		data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
	};
	let statement = service.build_request_channel_statement(sso, message_id, message, None)?;
	service
		.statement_store
		.submit_until_sent(&statement, "SSO statement-store")
		.await
		.map_err(|err| format!("SSO statement submit failed: {err}"))?;
	Ok(())
}

impl SsoRequestService {
	/// Build a statement on the session's request channel, recording
	/// `newest` as the request the channel now carries.
	///
	/// The store keeps one statement per channel and the later build wins, so
	/// the record and the build share one lock.
	fn build_request_channel_statement(
		&self,
		sso: &SsoSessionInfo,
		statement_request_id: String,
		message: RemoteMessage,
		newest: Option<String>,
	) -> Result<Vec<u8>, String> {
		let mut newest_request = self.newest_request.lock().expect("newest request mutex poisoned");
		let statement = build_outgoing_request_statement(
			sso,
			statement_request_id,
			vec![message],
			fresh_statement_expiry(),
		)?;
		*newest_request = newest;
		Ok(statement)
	}

	/// Withdraw the request sent as `message_id` from the paired host.
	///
	/// A `Cancel` replaces the newest statement on the request channel, so it
	/// is sent only while that is the request it names; otherwise it would
	/// replace another request instead. Sent in the background, so it neither
	/// holds up the withdrawn call's answer nor dies with its unwind grace.
	fn withdraw_request(&self, sso: &SsoSessionInfo, message_id: &str) {
		let withdrawal = {
			let mut newest_request =
				self.newest_request.lock().expect("newest request mutex poisoned");
			if newest_request.as_deref() != Some(message_id) {
				return;
			}
			let cancel_id = sso_message_id();
			let message = RemoteMessage {
				message_id: cancel_id.clone(),
				data: RemoteMessageData::V1(v1::RemoteMessage::Cancel(Withdrawal {
					message_id: message_id.to_string(),
				})),
			};
			*newest_request = None;
			build_outgoing_request_statement(
				sso,
				cancel_id,
				vec![message],
				fresh_statement_expiry(),
			)
		};
		let statement_store = self.statement_store.clone();
		let message_id = message_id.to_string();
		self.spawner.spawn(async move {
			let submitted = match withdrawal {
				Ok(statement) => statement_store
					.submit_until_sent(&statement, "SSO statement-store")
					.await
					.map_err(|err| err.to_string()),
				Err(reason) => Err(reason),
			};
			if let Err(reason) = submitted {
				warn!(%message_id, %reason, "could not withdraw the SSO request");
			}
		});
	}

	/// Send `request` to the paired signing host and await its typed answer.
	///
	/// The outer error is the transport's; the inner result is the peer's
	/// payload for this request type.
	pub async fn call<R: SsoRequest>(
		&self,
		cx: &CallContext,
		session: &SessionInfo,
		request: R,
	) -> Result<R::Response, SsoRemoteResponseError> {
		self.send(cx, session, sso_message_id(), request, PeerDisconnect::EndsWait)
			.await
	}

	/// Ask the paired signing host to move `session` to new keys, under the
	/// change's own `message_id`, so that sending it again names the request
	/// the signing host already answered.
	///
	/// The wait goes on through the signing host's disconnect of the keys the
	/// change replaces, which a served change is followed by.
	pub async fn send_rotation_request(
		&self,
		cx: &CallContext,
		session: &SessionInfo,
		message_id: String,
		request: RotateSessionRequest,
	) -> Result<RotateSessionResponse, SsoRemoteResponseError> {
		self.send(cx, session, message_id, request, PeerDisconnect::Ignored).await
	}

	#[instrument(skip_all, fields(runtime.method = "sso.remote_message.submit", action = R::NAME))]
	async fn send<R: SsoRequest>(
		&self,
		cx: &CallContext,
		session: &SessionInfo,
		message_id: String,
		request: R,
		peer_disconnect: PeerDisconnect,
	) -> Result<R::Response, SsoRemoteResponseError> {
		let sso = session
			.sso
			.as_ref()
			.ok_or_else(|| SsoRemoteResponseError::Failure("No SSO session state".to_string()))?;
		let key = SsoSessionKey::from_session(sso);
		let (_disconnect_guard, disconnect) = self.session_disconnects.subscribe(sso);
		if !key.matches(&self.session_state) {
			return Err(SsoRemoteResponseError::LocalDisconnected);
		}
		let statement = self.build_request_channel_statement(
			sso,
			message_id.clone(),
			RemoteMessage::request(message_id.clone(), request),
			Some(message_id.clone()),
		)?;
		let connect = core::pin::pin!(self.statement_store.client("SSO statement-store"));
		let rpc_client = match select(connect, cx.cancel().cancelled()).await {
			Either::Left((connected, _)) => connected.map_err(|err| connect_error(&err))?,
			Either::Right((reason, _)) => return Err(cancelled(cx, reason, &message_id)),
		};
		let own_subscription =
			subscribe_statement_topic(&rpc_client, sso.session_id_own, cx.cancel())
				.await
				.map_err(|err| subscribe_error(cx, &message_id, "own", &err))?;
		let peer_subscription =
			subscribe_statement_topic(&rpc_client, sso.session_id_peer, cx.cancel())
				.await
				.map_err(|err| subscribe_error(cx, &message_id, "peer", &err))?;
		let submit_client = rpc_client.clone();
		let session_state = self.session_state.clone();
		let submitting = Arc::new(AtomicBool::new(false));
		let submit_started = submitting.clone();
		let submit = async move {
			if !key.matches(&session_state) {
				return Err(SsoRemoteResponseError::LocalDisconnected);
			}
			submit_started.store(true, Ordering::Release);
			let submit_statement = || {
				statement_store_rpc::submit_sso(&submit_client, &statement, "pairing-host request")
			};
			retry_while_halted(
				submit_statement,
				StatementSubmitError::was_not_broadcast,
				&RealTimer,
				&CancellationToken::default(),
			)
			.await
			.map_err(|err| {
				let reason = format!("SSO statement submit failed: {err}");
				// A statement that was not broadcast, for want of a peer or of a
				// readable allowance, never reached the signing host.
				if err.was_not_broadcast() {
					SsoRemoteResponseError::ChainUnavailable(reason)
				} else {
					SsoRemoteResponseError::Failure(reason)
				}
			})
		}
		.boxed();
		let action = R::NAME;
		debug!(action, %message_id, "submitted SSO remote message, awaiting response");
		let mut withdrawal = RequestWithdrawal {
			service: self,
			session: sso,
			message_id: &message_id,
			call: cx,
			submitting: &submitting,
			armed: true,
		};
		let result = wait_for_sso_remote_response(
			RemoteResponseWait {
				own_statements: statement_subscription_stream(own_subscription, "own"),
				peer_statements: statement_subscription_stream(peer_subscription, "peer"),
				submit,
				session: sso,
				statement_request_id: &message_id,
				remote_message_id: &message_id,
				cancel: cx.cancel(),
				disconnect: Some(disconnect),
				peer_disconnect,
			},
			reply_matcher::<R>(&message_id),
		)
		.await;
		withdrawal.armed = matches!(
			&result,
			Err(SsoRemoteResponseError::Cancelled(error))
				if error.reason() == CancellationReason::Cancelled
		);
		let result = result.map_err(|reason| with_caller_request_id(cx, reason));
		match &result {
			Ok(_) => debug!(action, %message_id, "SSO remote response received"),
			Err(reason) => warn!(action, %message_id, %reason, "SSO remote message failed"),
		}
		if matches!(&result, Err(SsoRemoteResponseError::PeerDisconnected)) {
			self.handle_signing_host_disconnected(key).await;
		}
		result.map(|response| response.payload)
	}
}

/// `reason`, with a cancellation naming the caller's request when it has one.
fn with_caller_request_id(
	cx: &CallContext,
	reason: SsoRemoteResponseError,
) -> SsoRemoteResponseError {
	match reason {
		SsoRemoteResponseError::Cancelled(err) if !cx.request_id().is_empty() => {
			SsoRemoteResponseError::Cancelled(err.with_remote_message_id(cx.request_id()))
		},
		reason => reason,
	}
}

/// The error for request `message_id` once the caller gave it up for `reason`.
fn cancelled(
	cx: &CallContext,
	reason: CancellationReason,
	message_id: &str,
) -> SsoRemoteResponseError {
	let cancelled = SsoRemoteResponseError::Cancelled(CancelError::new(reason, message_id));
	with_caller_request_id(cx, cancelled)
}

/// The error for a People connection that did not open: `ChainUnavailable`
/// if the chain could not be reached or stayed halted, otherwise `Failure`.
fn connect_error(err: &StatementStoreRpcClientError) -> SsoRemoteResponseError {
	if err.is_unreachable() {
		SsoRemoteResponseError::ChainUnavailable(err.to_string())
	} else {
		SsoRemoteResponseError::Failure(err.to_string())
	}
}

/// The error for a failed `label` subscribe: `Cancelled` if the caller gave
/// up, `ChainUnavailable` if the chain stayed halted, otherwise `Failure`.
fn subscribe_error(
	cx: &CallContext,
	message_id: &str,
	label: &str,
	err: &subxt_rpcs::Error,
) -> SsoRemoteResponseError {
	if let Some(reason) = cx.cancel().reason() {
		return cancelled(cx, reason, message_id);
	}
	let reason = format!("SSO {label} statement-store subscribe failed: {err}");
	if says_chain_halted(err) {
		SsoRemoteResponseError::ChainUnavailable(reason)
	} else {
		SsoRemoteResponseError::Failure(reason)
	}
}

#[instrument(skip_all, fields(runtime.method = "sso.peer_disconnect.monitor"))]
async fn wait_for_sso_peer_disconnect(
	statement_store: StatementStoreRpc,
	session: SsoSessionInfo,
) -> Result<(), String> {
	let rpc_client = statement_store
		.client("SSO disconnect monitor")
		.await
		.map_err(|err| err.to_string())?;
	let mut subscription =
		statement_store_rpc::subscribe_match_all(&rpc_client, &[session.session_id_peer])
			.await
			.map_err(|err| format!("SSO disconnect monitor subscribe failed: {err}"))?;
	while let Some(item) = subscription.next().await {
		let value = item.map_err(|err| format!("SSO disconnect monitor item failed: {err}"))?;
		let page = parse_new_statements_result("sso-peer-disconnect-monitor".to_string(), &value)
			.map_err(|err| err.to_string())?;
		for statement in page.statements {
			let Some(SsoSessionStatement::RemoteMessages(messages)) = decode_sso_session_statement(
				&session,
				&statement,
				"truapi:sso-peer-disconnect-monitor",
			)?
			else {
				continue;
			};
			for message in messages {
				if message == Ok(v1::RemoteMessage::Disconnected) {
					return Ok(());
				}
			}
		}
	}
	Err("SSO disconnect monitor response stream ended".to_string())
}

#[cfg(test)]
mod tests;
