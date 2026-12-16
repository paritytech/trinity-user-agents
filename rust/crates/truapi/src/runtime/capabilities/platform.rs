//! Product-facing platform capability adapters.

use std::sync::Arc;

use crate::platform::{
	ExecutableKind, PermissionAuthorizationRequest, PermissionAuthorizationStatus,
	PermissionDecision, ProductId,
};
use futures::StreamExt;
use parity_scale_codec::{Decode, Encode};
use tracing::{instrument, warn};
use truapi::{
	CallContext, CallError, Subscription,
	api::{LocalStorage, Locale, Notifications, Permissions, System, Theme},
	latest, v01,
	versioned::{
		IntoLatest,
		local_storage::{
			HostLocalStorageChangeItem, HostLocalStorageClearError, HostLocalStorageClearRequest,
			HostLocalStorageClearResponse, HostLocalStorageReadError, HostLocalStorageReadRequest,
			HostLocalStorageReadResponse, HostLocalStorageSubscribeError,
			HostLocalStorageSubscribeRequest, HostLocalStorageWriteError,
			HostLocalStorageWriteRequest, HostLocalStorageWriteResponse,
		},
		locale::{
			HostLocaleLocalizeTimestampsError, HostLocaleLocalizeTimestampsRequest,
			HostLocaleLocalizeTimestampsResponse, HostLocaleSubscribeError,
			HostLocaleSubscribeItem, HostLocaleSubscribeRequest,
		},
		notifications::{
			HostNotificationAcknowledgeReceiverEventRequest,
			HostNotificationAcknowledgeReceiverEventResponse,
			HostNotificationDisableReceiverRequest, HostNotificationDisableReceiverResponse,
			HostNotificationReceiverEventsRequest, HostNotificationReceiverEventsResponse,
			HostNotificationReceiverStatusRequest, HostNotificationReceiverStatusResponse,
			HostNotificationReceivingError, HostNotificationRecordReceiptRequest,
			HostNotificationRecordReceiptResponse, HostNotificationReplaceReceiverRequest,
			HostNotificationReplaceReceiverResponse, HostPushNotificationCancelError,
			HostPushNotificationCancelRequest, HostPushNotificationCancelResponse,
			HostPushNotificationError, HostPushNotificationRequest, HostPushNotificationResponse,
			NotificationActivationAcknowledgeError, NotificationActivationAcknowledgeRequest,
			NotificationActivationAcknowledgeResponse, NotificationActivationEventsError,
			NotificationActivationEventsRequest, NotificationActivationEventsResponse,
		},
		permissions::{
			HostDevicePermissionError, HostDevicePermissionRequest, HostDevicePermissionResponse,
			RemotePermissionError, RemotePermissionRequest, RemotePermissionResponse,
		},
		system::{
			HostFeatureSupportedError, HostFeatureSupportedRequest, HostFeatureSupportedResponse,
			HostGetProductContextError, HostGetProductContextRequest,
			HostGetProductContextResponse, HostHandshakeError, HostHandshakeRequest,
			HostHandshakeResponse, HostInfoError, HostInfoRequest, HostInfoResponse,
			HostNavigateToError, HostNavigateToRequest, HostNavigateToResponse,
		},
		theme::{HostThemeSubscribeError, HostThemeSubscribeItem, HostThemeSubscribeRequest},
	},
};

use crate::{
	host_internal::{permissions::PermissionAuthorizationSnapshot, product_manifest::Granted},
	host_logic::{
		dotns::{NOTIFICATION_SETTINGS_URL, NavigateDecision, parse_navigate},
		features::feature_supported,
	},
	runtime::{
		AccountHolder, PERMISSION_DENIED_REASON, ProductRuntimeHost, authority::AuthorityError,
		versioning::version,
	},
};

#[async_trait::async_trait]
impl<H: AccountHolder> System for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "system.handshake"))]
	async fn handshake(
		&self,
		_cx: &CallContext,
		request: HostHandshakeRequest,
	) -> Result<HostHandshakeResponse, CallError<HostHandshakeError>> {
		let HostHandshakeRequest::V1(version) = request;
		if version.codec_version != truapi::WIRE_CODEC_VERSION {
			return Err(CallError::Domain(HostHandshakeError::V1(
				truapi::v01::HostHandshakeError::UnsupportedProtocolVersion,
			)));
		}
		// A worker that agreed the codec can take the core's calls, so a
		// funding provider's is handed the sessions it serves. Its own calls
		// are refused while no user session is current, so that waits for one.
		if self.connection.product.execution_kind == ExecutableKind::Worker {
			let connection = Arc::downgrade(&self.connection);
			let mut changes = self.connection.session_state.subscribe();
			self.connection.services.spawner.spawn(async move {
				while changes.next().await.is_some() {
					let Some(connection) = connection.upgrade() else { return };
					if connection.session_state.current().is_some() {
						connection.services.funding().connected(&connection.product.product_id);
						return;
					}
				}
			});
		}
		Ok(HostHandshakeResponse::V1)
	}

	#[instrument(skip_all, fields(runtime.method = "system.feature_supported"))]
	async fn feature_supported(
		&self,
		_cx: &CallContext,
		request: HostFeatureSupportedRequest,
	) -> Result<HostFeatureSupportedResponse, CallError<HostFeatureSupportedError>> {
		version(request)
			.exec(|inner| async move {
				let services = &self.connection.services;
				feature_supported(
					self.connection.platform.as_ref(),
					|version, features| services.draws_materials(version, features),
					inner,
				)
				.await
				.map_err(CallError::Domain)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "system.host_info"))]
	async fn host_info(
		&self,
		_cx: &CallContext,
		request: HostInfoRequest,
	) -> Result<HostInfoResponse, CallError<HostInfoError>> {
		version(request)
			.exec(|()| async move {
				let info = &self.connection.services.host_info;
				Ok(latest::HostInfoResponse {
					platform: info.platform.clone(),
					name: info.name.clone(),
					version: info.version.clone().unwrap_or_default(),
					truapi_version: env!("CARGO_PKG_VERSION").to_string(),
				})
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "system.navigate_to"))]
	async fn navigate_to(
		&self,
		cx: &CallContext,
		request: HostNavigateToRequest,
	) -> Result<HostNavigateToResponse, CallError<HostNavigateToError>> {
		version(request)
			.exec(|latest::HostNavigateToRequest { url }| async move {
				let resolved = match parse_navigate(&url, self.connection.services.stack()) {
					NavigateDecision::Reject { reason } => {
						return Err(CallError::Domain(latest::HostNavigateToError::Unknown {
							reason,
						}));
					},
					// dotNS, localhost and a host-handled Pocket target all resolve
					// back into the host's own product surface, which is already gated
					// by the product sandbox. None reaches an arbitrary internet host,
					// so none consumes a grant.
					NavigateDecision::DotName { canonical_url, .. } |
					NavigateDecision::Localhost { canonical_url, .. } |
					NavigateDecision::Pocket { canonical_url, .. } |
					NavigateDecision::PocketCollection { canonical_url, .. } => canonical_url,
					NavigateDecision::NotificationSettings => NOTIFICATION_SETTINGS_URL.to_owned(),
					NavigateDecision::External { url } => {
						let status = self
							.connection
							.permissions_service()
							.authorize_device(latest::HostDevicePermissionRequest::OpenUrl)
							.await
							.map_err(|error| CallError::HostFailure {
								reason: format!("permission storage failed: {error:?}"),
							})?;
						if status != PermissionAuthorizationStatus::Authorized {
							return Err(CallError::Domain(
								latest::HostNavigateToError::PermissionDenied,
							));
						}
						url
					},
				};
				if let Some(reason) = cx.cancel().reason() {
					return Err(CallError::Domain(latest::HostNavigateToError::Unknown {
						reason: format!("navigation {reason}"),
					}));
				}
				self.connection.platform.navigate_to(resolved).await.map_err(CallError::Domain)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "system.get_product_context"))]
	async fn get_product_context(
		&self,
		_cx: &CallContext,
		request: HostGetProductContextRequest,
	) -> Result<HostGetProductContextResponse, CallError<HostGetProductContextError>> {
		version(request)
			.exec(|()| async move {
				Ok(latest::HostGetProductContextResponse {
					product_id: self.connection.product.product_id.clone(),
				})
			})
			.await
	}
}

impl<H: AccountHolder> ProductRuntimeHost<H> {
	/// Keep the user's `decision` on `request` if it still answers the question
	/// `snapshot` was taken for, and nothing withdrew that question since:
	/// `current` turns false once the call is cancelled, the session changes or
	/// this permission is changed. `NotDetermined` when the answer is dropped.
	async fn commit_permission_answer(
		&self,
		product_id: &ProductId,
		request: &PermissionAuthorizationRequest,
		snapshot: &PermissionAuthorizationSnapshot,
		decision: PermissionDecision,
		current: &(impl Fn() -> bool + Sync),
	) -> Result<PermissionAuthorizationStatus, latest::GenericError> {
		let _guard = self.connection.services.media_permission_gate.lock().await;
		if !current() {
			return Ok(PermissionAuthorizationStatus::NotDetermined);
		}
		let service = self.connection.permissions_service();
		// The OS may have refused since, which the snapshot does not show.
		if service.authorization_status(request).await? !=
			PermissionAuthorizationStatus::NotDetermined
		{
			return Ok(PermissionAuthorizationStatus::NotDetermined);
		}
		if !current() {
			return Ok(PermissionAuthorizationStatus::NotDetermined);
		}
		// Nothing is awaited from here to the write, so a later cancel does not
		// undo a decision the user made.
		self.connection.services.advance_permission_revision(product_id, request);
		let status = service
			.record_permission_decision_if_unchanged(snapshot, decision, false)
			.await?;
		if status == PermissionAuthorizationStatus::NotDetermined {
			return Ok(status);
		}
		if status != PermissionAuthorizationStatus::Authorized {
			self.connection.services.notify_media_permission_revoked(product_id, request);
		}
		Ok(status)
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> Permissions for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "permissions.authorize_device_permission"))]
	async fn authorize_device_permission(
		&self,
		_cx: &CallContext,
		request: HostDevicePermissionRequest,
	) -> Result<HostDevicePermissionResponse, CallError<HostDevicePermissionError>> {
		version(request)
			.exec(|inner| async move {
				let service = self.connection.permissions_service();
				match service.authorize_device(inner).await {
					Ok(decision) => Ok(latest::HostDevicePermissionResponse {
						granted: decision == PermissionAuthorizationStatus::Authorized,
					}),
					Err(err) => Err(CallError::HostFailure {
						reason: format!("permission storage failed: {err:?}"),
					}),
				}
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "permissions.authorize_remote_permission"))]
	async fn authorize_remote_permission(
		&self,
		_cx: &CallContext,
		request: RemotePermissionRequest,
	) -> Result<RemotePermissionResponse, CallError<RemotePermissionError>> {
		version(request)
			.exec(|inner| async move {
				let service = self.connection.permissions_service();
				match service.authorize_remote(inner).await {
					Ok(decision) => Ok(latest::RemotePermissionResponse {
						granted: decision == PermissionAuthorizationStatus::Authorized,
					}),
					Err(err) => Err(CallError::HostFailure {
						reason: format!("permission storage failed: {err:?}"),
					}),
				}
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "permissions.request_device_permission"))]
	async fn request_device_permission(
		&self,
		cx: &CallContext,
		request: HostDevicePermissionRequest,
	) -> Result<HostDevicePermissionResponse, CallError<HostDevicePermissionError>> {
		version(request)
			.exec(|inner| async move {
				let product_id = self.connection.product_id();
				let service = self.connection.permissions_service();
				let request = PermissionAuthorizationRequest::Device(inner);
				let session = self.accounts.current_session();
				let revision = {
					let _guard = self.connection.services.media_permission_gate.lock().await;
					self.connection.services.permission_revision(product_id, &request)
				};
				let caller_waits = || {
					self.accounts.current_session().map(|value| value.validation_id) ==
						session.as_ref().map(|value| value.validation_id.clone()) &&
						!cx.cancel().is_cancelled()
				};
				let current = || {
					self.connection.services.permission_revision(product_id, &request) == revision &&
						caller_waits()
				};
				let decision = service
					.check_or_prompt_device_fenced(inner, |snapshot, decision| {
						let current = &current;
						let request = &request;
						async move {
							self.commit_permission_answer(
								product_id, request, &snapshot, decision, current,
							)
							.await
						}
					})
					.await;
				let _guard = self.connection.services.media_permission_gate.lock().await;
				if !caller_waits() {
					return Err(CallError::Denied);
				}
				let decision = match decision {
					Ok(_) => service.authorization_status(&request).await,
					Err(error) => Err(error),
				};
				if !caller_waits() {
					return Err(CallError::Denied);
				}
				match decision {
					Ok(decision) => Ok(latest::HostDevicePermissionResponse {
						granted: decision == PermissionAuthorizationStatus::Authorized,
					}),
					Err(err) => Err(CallError::HostFailure {
						reason: format!("permission storage failed: {err:?}"),
					}),
				}
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "permissions.request_remote_permission"))]
	async fn request_remote_permission(
		&self,
		cx: &CallContext,
		request: RemotePermissionRequest,
	) -> Result<RemotePermissionResponse, CallError<RemotePermissionError>> {
		version(request)
			.exec(|inner| async move {
				let inner = self.connection.serve(inner)?;
				let product_id = self.connection.product_id();
				let service = self.connection.permissions_service();
				let decision = if matches!(inner.permission, latest::RemotePermission::Calling) {
					let (session, identity) = self
						.connection
						.media_accounts
						.resolve_identity(cx, &self.connection.product)
						.await
						.map_err(|error| match error {
							AuthorityError::Rejected => CallError::Denied,
							error => CallError::HostFailure { reason: error.to_string() },
						})?;
					let request = PermissionAuthorizationRequest::Calling {
						network: identity.network,
						account: identity.account,
					};
					let revision = {
						let _guard = self.connection.services.media_permission_gate.lock().await;
						self.connection.services.permission_revision(product_id, &request)
					};
					let caller_waits = || {
						self.accounts
							.current_session()
							.is_some_and(|value| value.validation_id == session.validation_id) &&
							!cx.cancel().is_cancelled()
					};
					let current = || {
						self.connection.services.permission_revision(product_id, &request) ==
							revision && caller_waits()
					};
					let decision = service
						.check_or_prompt_calling(
							identity.network,
							identity.account,
							|snapshot, status| {
								let request = &request;
								let current = &current;
								async move {
									let decision = match status {
										PermissionAuthorizationStatus::Authorized => {
											PermissionDecision::AllowAlways
										},
										PermissionAuthorizationStatus::Denied => {
											PermissionDecision::Deny
										},
										PermissionAuthorizationStatus::NotDetermined => {
											return Ok(status);
										},
									};
									self.commit_permission_answer(
										product_id, request, &snapshot, decision, current,
									)
									.await
								}
							},
						)
						.await;
					let _guard = self.connection.services.media_permission_gate.lock().await;
					if !caller_waits() {
						return Err(CallError::Denied);
					}
					let decision = match decision {
						Ok(_) => service.authorization_status(&request).await,
						Err(error) => Err(error),
					};
					if !caller_waits() {
						return Err(CallError::Denied);
					}
					drop(_guard);
					if matches!(decision, Ok(PermissionAuthorizationStatus::Authorized)) {
						self.prepare_granted_calling(cx, &session, &request).await.map_err(
							|error| match error {
								CallError::Denied => CallError::Denied,
								_ => CallError::HostFailure {
									reason: "calling is unavailable".into(),
								},
							},
						)?;
					}
					decision
				} else {
					service.check_or_prompt_remote(inner.into_inner()).await
				};
				match decision {
					Ok(decision) => Ok(latest::RemotePermissionResponse {
						granted: decision == PermissionAuthorizationStatus::Authorized,
					}),
					Err(err) => Err(CallError::HostFailure {
						reason: format!("permission storage failed: {err:?}"),
					}),
				}
			})
			.await
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> LocalStorage for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "local_storage.read"))]
	async fn read(
		&self,
		_cx: &CallContext,
		request: HostLocalStorageReadRequest,
	) -> Result<HostLocalStorageReadResponse, CallError<HostLocalStorageReadError>> {
		version(request)
			.exec(|latest::HostLocalStorageReadRequest { product, key }| async move {
				// One refusal for every reason the grant is not held: telling them apart
				// would make this call a probe for which products exist and which hold
				// data. A prompt is not the fallback either, since stored values are
				// opaque bytes nobody could inspect to approve.
				let access_not_granted =
					|| CallError::Domain(latest::HostLocalStorageReadError::AccessNotGranted);
				let owner = match product {
					Some(target) => {
						let target = self.connection.serve(target)?;
						if !self
							.connection
							.holds_cross_product_scope(&target, Granted::Storage)
							.await
						{
							return Err(access_not_granted());
						}
						target.into_inner()
					},
					None => self.connection.product_id().clone(),
				};

				self.connection
					.platform
					.read(self.connection.product_storage_key(&owner, key))
					.await
					.map(|value| latest::HostLocalStorageReadResponse { value })
					.map_err(|err| CallError::Domain(err.into()))
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "local_storage.write"))]
	async fn write(
		&self,
		_cx: &CallContext,
		request: HostLocalStorageWriteRequest,
	) -> Result<HostLocalStorageWriteResponse, CallError<HostLocalStorageWriteError>> {
		version(request)
			.exec(|latest::HostLocalStorageWriteRequest { key, value }| async move {
				let storage_key =
					self.connection.product_storage_key(self.connection.product_id(), key);
				self.connection
					.platform
					.write(storage_key, value)
					.await
					.map_err(CallError::Domain)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "local_storage.clear"))]
	async fn clear(
		&self,
		_cx: &CallContext,
		request: HostLocalStorageClearRequest,
	) -> Result<HostLocalStorageClearResponse, CallError<HostLocalStorageClearError>> {
		version(request)
			.exec(|latest::HostLocalStorageClearRequest { key }| async move {
				self.connection
					.platform
					.clear(self.connection.product_storage_key(self.connection.product_id(), key))
					.await
					.map_err(CallError::Domain)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "local_storage.subscribe"))]
	async fn subscribe(
		&self,
		_cx: &CallContext,
		request: HostLocalStorageSubscribeRequest,
	) -> Subscription<HostLocalStorageChangeItem, CallError<HostLocalStorageSubscribeError>> {
		version(request)
			.exec(|latest::HostLocalStorageSubscribeRequest { key }| async move {
				// A write that left the bytes alone is not a change, and the
				// subscription is where that holds for every host: the core cannot
				// know whether one reports repeats, and withholding the write instead
				// would hide it from a host hanging quota or sync off it.
				let mut delivered: Option<Option<Vec<u8>>> = None;
				let stream = self
					.connection
					.platform
					.subscribe_storage(
						self.connection.product_storage_key(self.connection.product_id(), key),
					)
					.filter_map(move |item| {
						let next = match item {
							Ok(item) if delivered.as_ref() == Some(&item.value) => None,
							Ok(item) => {
								delivered = Some(item.value.clone());
								Some(Ok(item))
							},
							Err(error) => {
								warn!(
									reason = %error.reason,
									"local storage subscription platform stream failed"
								);
								Some(Err(CallError::HostFailure { reason: error.reason }))
							},
						};
						core::future::ready(next)
					});
				Subscription::new(stream)
			})
			.await
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> Theme for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "theme.subscribe"))]
	async fn subscribe(
		&self,
		_cx: &CallContext,
		request: HostThemeSubscribeRequest,
	) -> Subscription<HostThemeSubscribeItem, CallError<HostThemeSubscribeError>> {
		version(request)
			.exec(|()| async move {
				let stream = self.connection.platform.subscribe_theme().map(|item| {
					item.map_err(|error| {
						warn!(reason = %error.reason, "theme platform stream failed");
						CallError::HostFailure { reason: error.reason }
					})
				});
				Subscription::new(stream)
			})
			.await
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> Locale for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "locale.localize_timestamps"))]
	async fn localize_timestamps(
		&self,
		_cx: &CallContext,
		request: HostLocaleLocalizeTimestampsRequest,
	) -> Result<HostLocaleLocalizeTimestampsResponse, CallError<HostLocaleLocalizeTimestampsError>>
	{
		let request = request.into_latest();
		if request.timestamps_ms.len() > 128 ||
			request.timestamps_ms.iter().any(|timestamp| *timestamp > 253_402_300_799_999) ||
			request.language_tag.is_empty() ||
			request.time_zone.is_empty()
		{
			return Err(CallError::Domain(HostLocaleLocalizeTimestampsError::V1(
				truapi::latest::GenericError {
					reason: "Invalid local time conversion request".into(),
				},
			)));
		}
		let count = request.timestamps_ms.len();
		let response = self
			.connection
			.platform
			.localize_timestamps(request)
			.await
			.map_err(|error| CallError::Domain(HostLocaleLocalizeTimestampsError::V1(error)))?;
		if response.timestamps.len() != count {
			return Err(CallError::HostFailure {
				reason: "Host returned an incomplete local time conversion".into(),
			});
		}
		Ok(HostLocaleLocalizeTimestampsResponse::V1(response))
	}
	#[instrument(skip_all, fields(runtime.method = "locale.subscribe"))]
	async fn subscribe(
		&self,
		_cx: &CallContext,
		request: HostLocaleSubscribeRequest,
	) -> Subscription<HostLocaleSubscribeItem, CallError<HostLocaleSubscribeError>> {
		version(request)
			.exec(|()| async move {
				let stream = self.connection.platform.subscribe_locale().map(|item| {
					item.map_err(|error| {
						warn!(reason = %error.reason, "locale platform stream failed");
						CallError::HostFailure { reason: error.reason }
					})
				});
				Subscription::new(stream)
			})
			.await
	}
}

// Scheduling belongs to the platform; receiving belongs to its sole resident
// engine or explicitly forwarded external owner, never to a product lifetime.

impl<H: AccountHolder> ProductRuntimeHost<H> {
	async fn forwarded_receiving<R: Decode>(
		&self,
		action: u8,
		payload: Vec<u8>,
	) -> Result<Option<R>, CallError<HostNotificationReceivingError>> {
		let Some(bytes) = self
			.connection
			.platform
			.receiver_command(self.connection.product_id().to_string(), action, payload)
			.await
			.map_err(|error| CallError::HostFailure { reason: error.reason })?
		else {
			return Ok(None);
		};
		let mut input = bytes.as_slice();
		let result = Result::<R, crate::latest::HostNotificationReceivingError>::decode(&mut input)
			.map_err(|_| CallError::HostFailure {
				reason: "invalid receiving owner response".into(),
			})?;
		if !input.is_empty() {
			return Err(CallError::HostFailure {
				reason: "trailing receiving owner response bytes".into(),
			});
		}
		result
			.map(Some)
			.map_err(|error| CallError::Domain(HostNotificationReceivingError::V1(error)))
	}

	async fn receiving_execution_authority(
		&self,
	) -> Result<crate::platform::ReceivingAuthority, CallError<HostNotificationReceivingError>> {
		let authority = self
			.connection
			.platform
			.receiver_authority(self.connection.product_id().as_str())
			.await
			.map_err(|error| CallError::HostFailure { reason: error.reason })?
			.ok_or(CallError::Domain(HostNotificationReceivingError::V1(
				crate::latest::HostNotificationReceivingError::Unsupported,
			)))?;
		if authority.product_id != self.connection.product_id().as_str() {
			return Err(CallError::Domain(HostNotificationReceivingError::V1(
				crate::latest::HostNotificationReceivingError::PermissionDenied,
			)));
		}
		Ok(authority)
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> Notifications for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "notifications.send_push_notification"))]
	async fn send_push_notification(
		&self,
		cx: &CallContext,
		request: HostPushNotificationRequest,
	) -> Result<HostPushNotificationResponse, CallError<HostPushNotificationError>> {
		version(request)
			.exec(|mut notification| async move {
				let status = self
					.connection
					.permissions_service()
					.authorize_device(latest::HostDevicePermissionRequest::Notifications)
					.await
					.map_err(|err| CallError::HostFailure {
						reason: format!("permission storage failed: {err:?}"),
					})?;
				if status != PermissionAuthorizationStatus::Authorized {
					return Err(CallError::Domain(latest::HostPushNotificationError::Unknown {
						reason: PERMISSION_DENIED_REASON.to_string(),
					}));
				}
				if let Some(reason) = cx.cancel().reason() {
					return Err(CallError::Domain(latest::HostPushNotificationError::Unknown {
						reason: format!("notification {reason}"),
					}));
				}
				let trusted =
					self.connection.services.stack().trusts(&self.connection.product.product_id);
				notification.title = notification
					.title
					.filter(|_| trusted)
					.map(|title| title.trim_matches(is_blank_title_char).to_string())
					.filter(|title| !title.is_empty());
				self.connection.platform.push_notification(notification).await.map_err(|err| {
					CallError::Domain(latest::HostPushNotificationError::Unknown {
						reason: err.reason,
					})
				})
			})
			.await
	}

	async fn receiver_status(
		&self,
		_cx: &CallContext,
		_request: HostNotificationReceiverStatusRequest,
	) -> Result<HostNotificationReceiverStatusResponse, CallError<HostNotificationReceivingError>>
	{
		if let Some(status) = self.forwarded_receiving(2, Vec::new()).await? {
			return Ok(HostNotificationReceiverStatusResponse::V1(status));
		}
		let authority = match self.receiving_execution_authority().await {
			Ok(authority) => authority,
			Err(CallError::Domain(HostNotificationReceivingError::V1(
				crate::latest::HostNotificationReceivingError::Unsupported,
			))) => {
				return Ok(HostNotificationReceiverStatusResponse::V1(
					crate::latest::HostNotificationReceiverStatus {
						supported: false,
						os_permission: false,
						consent: false,
						enabled: false,
						revision: 0,
						sync_pending: false,
						transport_ready: false,
					},
				));
			},
			Err(error) => return Err(error),
		};
		self.connection
			.services
			.receiving
			.for_execution(authority)
			.status()
			.await
			.map(HostNotificationReceiverStatusResponse::V1)
			.map_err(|error| CallError::Domain(HostNotificationReceivingError::V1(error)))
	}

	async fn replace_receiver(
		&self,
		cx: &CallContext,
		request: HostNotificationReplaceReceiverRequest,
	) -> Result<HostNotificationReplaceReceiverResponse, CallError<HostNotificationReceivingError>>
	{
		let HostNotificationReplaceReceiverRequest::V1(request) = request;
		let status = self
			.connection
			.permissions_service()
			.authorize_device(latest::HostDevicePermissionRequest::Notifications)
			.await
			.map_err(|error| {
				CallError::Domain(HostNotificationReceivingError::V1(
					crate::latest::HostNotificationReceivingError::Storage {
						reason: format!("permission storage failed: {error:?}"),
					},
				))
			})?;
		if status != PermissionAuthorizationStatus::Authorized {
			return Err(CallError::Domain(HostNotificationReceivingError::V1(
				crate::latest::HostNotificationReceivingError::PermissionDenied,
			)));
		}
		if let Some(reason) = cx.cancel().reason() {
			return Err(CallError::Domain(HostNotificationReceivingError::V1(
				crate::latest::HostNotificationReceivingError::InvalidRequest {
					reason: format!("receiving enrollment {reason}"),
				},
			)));
		}
		if let Some(status) = self.forwarded_receiving(3, request.encode()).await? {
			return Ok(HostNotificationReplaceReceiverResponse::V1(status));
		}
		let authority = self.receiving_execution_authority().await?;
		self.connection
			.services
			.receiving
			.for_execution(authority)
			.replace(request.expected_revision, request.watches)
			.await
			.map(HostNotificationReplaceReceiverResponse::V1)
			.map_err(|error| CallError::Domain(HostNotificationReceivingError::V1(error)))
	}

	async fn disable_receiver(
		&self,
		_cx: &CallContext,
		request: HostNotificationDisableReceiverRequest,
	) -> Result<HostNotificationDisableReceiverResponse, CallError<HostNotificationReceivingError>>
	{
		let HostNotificationDisableReceiverRequest::V1(request) = request;
		if let Some(status) = self.forwarded_receiving(4, request.encode()).await? {
			return Ok(HostNotificationDisableReceiverResponse::V1(status));
		}
		let authority = self.receiving_execution_authority().await?;
		self.connection
			.services
			.receiving
			.for_execution(authority)
			.disable(request.expected_revision)
			.await
			.map(HostNotificationDisableReceiverResponse::V1)
			.map_err(|error| CallError::Domain(HostNotificationReceivingError::V1(error)))
	}

	async fn record_receipt(
		&self,
		_cx: &CallContext,
		request: HostNotificationRecordReceiptRequest,
	) -> Result<HostNotificationRecordReceiptResponse, CallError<HostNotificationReceivingError>> {
		let HostNotificationRecordReceiptRequest::V1(request) = request;
		if let Some(outcome) = self.forwarded_receiving(5, request.encode()).await? {
			return Ok(HostNotificationRecordReceiptResponse::V1(outcome));
		}
		let authority = self.receiving_execution_authority().await?;
		self.connection
			.services
			.receiving
			.for_execution(authority)
			.receipt(request.revision, request.watch_id, request.event_id, request.kind)
			.await
			.map(HostNotificationRecordReceiptResponse::V1)
			.map_err(|error| CallError::Domain(HostNotificationReceivingError::V1(error)))
	}

	async fn receiver_events(
		&self,
		_cx: &CallContext,
		request: HostNotificationReceiverEventsRequest,
	) -> Result<HostNotificationReceiverEventsResponse, CallError<HostNotificationReceivingError>>
	{
		let HostNotificationReceiverEventsRequest::V1(request) = request;
		if let Some(events) = self.forwarded_receiving(6, request.encode()).await? {
			return Ok(HostNotificationReceiverEventsResponse::V1(events));
		}
		let authority = self.receiving_execution_authority().await?;
		self.connection
			.services
			.receiving
			.for_execution(authority)
			.events(request.after_sequence)
			.await
			.map(HostNotificationReceiverEventsResponse::V1)
			.map_err(|error| CallError::Domain(HostNotificationReceivingError::V1(error)))
	}

	async fn acknowledge_receiver_event(
		&self,
		_cx: &CallContext,
		request: HostNotificationAcknowledgeReceiverEventRequest,
	) -> Result<
		HostNotificationAcknowledgeReceiverEventResponse,
		CallError<HostNotificationReceivingError>,
	> {
		let HostNotificationAcknowledgeReceiverEventRequest::V1(request) = request;
		if let Some(()) = self.forwarded_receiving(7, request.encode()).await? {
			return Ok(HostNotificationAcknowledgeReceiverEventResponse::V1);
		}
		let authority = self.receiving_execution_authority().await?;
		self.connection
			.services
			.receiving
			.for_execution(authority)
			.acknowledge(request.sequence)
			.await
			.map(|()| HostNotificationAcknowledgeReceiverEventResponse::V1)
			.map_err(|error| CallError::Domain(HostNotificationReceivingError::V1(error)))
	}

	#[instrument(skip_all, fields(runtime.method = "notifications.activation_events"))]
	async fn activation_events(
		&self,
		_cx: &CallContext,
		request: NotificationActivationEventsRequest,
	) -> Result<NotificationActivationEventsResponse, CallError<NotificationActivationEventsError>>
	{
		let NotificationActivationEventsRequest::V1 = request;
		let events = self
			.connection
			.platform
			.activation_events()
			.await
			.map_err(|err| CallError::Domain(NotificationActivationEventsError::V1(err)))?;
		if events.events.len() > 32 {
			return Err(CallError::HostFailure {
				reason: "notification activation batch exceeds 32 events".to_string(),
			});
		}
		Ok(NotificationActivationEventsResponse::V1(events))
	}

	#[instrument(skip_all, fields(runtime.method = "notifications.acknowledge_activation"))]
	async fn acknowledge_activation(
		&self,
		_cx: &CallContext,
		request: NotificationActivationAcknowledgeRequest,
	) -> Result<
		NotificationActivationAcknowledgeResponse,
		CallError<NotificationActivationAcknowledgeError>,
	> {
		let NotificationActivationAcknowledgeRequest::V1(
			v01::NotificationActivationAcknowledgeRequest { sequence },
		) = request;
		self.connection
			.platform
			.acknowledge_activation(v01::NotificationActivationAcknowledgeRequest { sequence })
			.await
			.map(|()| NotificationActivationAcknowledgeResponse::V1)
			.map_err(|err| CallError::Domain(NotificationActivationAcknowledgeError::V1(err)))
	}
	#[instrument(skip_all, fields(runtime.method = "notifications.cancel_push_notification"))]
	async fn cancel_push_notification(
		&self,
		_cx: &CallContext,
		request: HostPushNotificationCancelRequest,
	) -> Result<HostPushNotificationCancelResponse, CallError<HostPushNotificationCancelError>> {
		version(request)
			.exec(|latest::HostPushNotificationCancelRequest { id }| async move {
				self.connection
					.platform
					.cancel_notification(id)
					.await
					.map_err(|err| CallError::Domain(latest::GenericError { reason: err.reason }))
			})
			.await
	}
}

fn is_blank_title_char(character: char) -> bool {
	character.is_whitespace() ||
		matches!(character, '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{2060}' | '\u{FEFF}')
}
