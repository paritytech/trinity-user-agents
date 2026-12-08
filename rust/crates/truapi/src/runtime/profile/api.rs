//! Product-facing prototype Profile methods and their host-side authority checks.

use std::{sync::Arc, time::Duration};

use futures::{FutureExt, pin_mut};
use tracing::instrument;
use truapi::{
	CallContext, CallError,
	api::Profile,
	latest,
	versioned::{
		Versioned,
		profile::{
			HostProfileDiscloseError, HostProfileDiscloseRequest, HostProfileDiscloseResponse,
			HostProfileOwnStatusError, HostProfileOwnStatusRequest, HostProfileOwnStatusResponse,
			HostProfilePlaceContactAvatarsError, HostProfilePlaceContactAvatarsRequest,
			HostProfilePlaceContactAvatarsResponse, HostProfilePresentContactError,
			HostProfilePresentContactRequest, HostProfilePresentContactResponse,
			HostProfilePresentError, HostProfilePresentOwnError, HostProfilePresentOwnRequest,
			HostProfilePresentOwnResponse, HostProfilePresentRequest, HostProfilePresentResponse,
			HostProfileRetractError, HostProfileRetractRequest, HostProfileRetractResponse,
		},
	},
};

use super::{
	Disclosure, ProfileOwner, avatars, clear_disclosure, read_disclosure, received_app_reference,
	received_reference, write_disclosure,
};
use crate::{
	platform::{
		ExecutableKind, PermissionAuthorizationStatus, PresentedContactProfile, ProductId,
		ProfilePlatform, SharedContactProfile,
	},
	runtime::{
		AccountHolder, AuthoritySession, ProductRuntimeHost, contacts::ContactResolutionError,
		resolve_contact_accounts, versioning::version,
	},
};

const CONTACT_USERNAME_BUDGET: Duration = Duration::from_secs(2);
const MAX_PROFILE_REFERENCE_BYTES: usize = 2048;

pub(in crate::runtime) fn is_screened_profile_reference(reference: &str) -> bool {
	!reference.is_empty() &&
		reference.len() <= MAX_PROFILE_REFERENCE_BYTES &&
		reference.bytes().all(|byte| byte.is_ascii_graphic())
}

impl<H: AccountHolder> ProductRuntimeHost<H> {
	fn profile_platform<E>(&self) -> Result<Arc<dyn ProfilePlatform>, CallError<E>> {
		self.connection
			.profile_platform
			.clone()
			.or_else(|| self.connection.services.profile_platform())
			.ok_or(CallError::Unsupported)
	}

	fn profile_session(&self) -> Option<(AuthoritySession, ProfileOwner)> {
		let session = self.accounts.current_session()?;
		let owner = ProfileOwner {
			root_public_key: session.public_key,
			genesis_hash: self.connection.services.stack().chains().people,
		};
		Some((session, owner))
	}

	async fn profile_contact_username(
		&self,
		session: &AuthoritySession,
		peer: [u8; 32],
	) -> Option<String> {
		let request = self
			.accounts
			.holder()
			.contact_username(session, self.connection.product_id(), peer)
			.fuse();
		let deadline = futures_timer::Delay::new(CONTACT_USERNAME_BUDGET).fuse();
		pin_mut!(request, deadline);
		futures::select! {
			username = request => username,
			() = deadline => None,
		}
	}

	async fn resolve_profile_handles(
		&self,
		requested: &[[u8; 32]],
	) -> Result<Vec<([u8; 32], Option<[u8; 32]>)>, ContactResolutionError> {
		if requested.is_empty() {
			return Ok(Vec::new());
		}
		let (platform, key, _) = self.contacts_picker().map_err(|error| match error {
			CallError::Unsupported => ContactResolutionError::Unsupported,
			CallError::Domain(latest::HostContactsPickError::NotConnected) => {
				ContactResolutionError::NotConnected
			},
			CallError::Domain(latest::HostContactsPickError::Unknown { reason }) => {
				ContactResolutionError::Host(reason)
			},
			other => ContactResolutionError::Host(format!("{other:?}")),
		})?;
		resolve_contact_accounts(&self.connection.services, platform.as_ref(), &key, requested)
			.await
	}

	fn profile_changed(&self, session: &AuthoritySession, owner: ProfileOwner) {
		self.accounts.holder().profile_disclosure_changed(session);
		let services = &self.connection.services;
		services.contact_avatars.redraw_owner(owner, &services.spawner);
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> Profile for ProductRuntimeHost<H> {
	#[instrument(skip_all, fields(runtime.method = "profile.present"))]
	async fn present(
		&self,
		_cx: &CallContext,
		request: HostProfilePresentRequest,
	) -> Result<HostProfilePresentResponse, CallError<HostProfilePresentError>> {
		version(request)
			.exec(|request| async move {
				let platform = self.profile_platform()?;
				if !is_screened_profile_reference(&request.reference) {
					return Err(CallError::Domain(
						latest::HostProfilePresentError::InvalidReference,
					));
				}
				platform
					.present_profile(&self.connection.product, request)
					.await
					.map_err(CallError::Domain)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "profile.disclose"))]
	async fn disclose(
		&self,
		_cx: &CallContext,
		request: HostProfileDiscloseRequest,
	) -> Result<HostProfileDiscloseResponse, CallError<HostProfileDiscloseError>> {
		version(request)
			.exec(|request| async move {
				use latest::{HostProfileDiscloseError as Error, ProfileAudience};
				let unknown =
					|reason: &str| CallError::Domain(Error::Unknown { reason: reason.into() });
				if self.connection.product.execution_kind != ExecutableKind::App {
					return Err(CallError::Denied);
				}
				if !is_screened_profile_reference(&request.reference) {
					return Err(CallError::Domain(Error::InvalidReference));
				}
				let (session, owner) =
					self.profile_session().ok_or(CallError::Domain(Error::NotConnected))?;
				if request.audiences.len() > 64 {
					return Err(unknown("too many profile audiences"));
				}
				let mut all_chat_apps = false;
				let mut app_products = Vec::new();
				let mut handles = Vec::new();
				for audience in request.audiences {
					match audience {
						ProfileAudience::ChatApps => all_chat_apps = true,
						ProfileAudience::App { product_id } => {
							let product: ProductId = product_id
								.parse()
								.map_err(|_| unknown("invalid profile audience"))?;
							app_products.push(product.into());
						},
						ProfileAudience::Contacts { handles: selected } => {
							if selected.len() > 4096usize.saturating_sub(handles.len()) {
								return Err(unknown("too many profile contacts"));
							}
							handles.extend(selected.into_iter().map(|handle| handle.bytes));
						},
					}
				}
				app_products.sort_unstable();
				app_products.dedup();
				handles.sort_unstable();
				handles.dedup();
				let status = self
					.connection
					.permissions_service()
					.check_or_prompt_profile_disclosure()
					.await
					.map_err(|error| CallError::Domain(Error::Unknown { reason: error.reason }))?;
				if status != PermissionAuthorizationStatus::Authorized {
					return Err(CallError::Domain(Error::PermissionDenied));
				}
				let services = &self.connection.services;
				let guard = services.profile_state_gate.lock().await;
				let generation = services.contact_handle_cache.generation();
				let mut contacts = self
					.resolve_profile_handles(&handles)
					.await
					.map_err(|_| unknown("profile contacts unavailable"))?
					.into_iter()
					.map(|(_, account)| account)
					.collect::<Option<Vec<_>>>()
					.ok_or_else(|| unknown("invalid profile audience"))?;
				if self.accounts.holder().require_current_session(&session).is_err() {
					return Err(CallError::Domain(Error::NotConnected));
				}
				if !contacts.is_empty() && services.contact_handle_cache.generation() != generation
				{
					return Err(unknown("profile contacts changed"));
				}
				contacts.sort_unstable();
				contacts.dedup();
				let disclosure = Disclosure {
					product_id: self.connection.product_id().to_string(),
					reference: request.reference,
					revision: crate::unix_time::current_unix_secs().saturating_mul(1000),
					all_chat_apps,
					app_products,
					contacts,
				};
				write_disclosure(self.connection.platform.as_ref(), owner, &disclosure)
					.await
					.map_err(|reason| CallError::Domain(Error::Unknown { reason }))?;
				drop(guard);
				self.profile_changed(&session, owner);
				Ok(())
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "profile.retract"))]
	async fn retract(
		&self,
		_cx: &CallContext,
		request: HostProfileRetractRequest,
	) -> Result<HostProfileRetractResponse, CallError<HostProfileRetractError>> {
		version(request)
			.exec(|()| async move {
				use latest::HostProfileRetractError as Error;
				let unknown = |reason| CallError::Domain(Error::Unknown { reason });
				if self.connection.product.execution_kind != ExecutableKind::App {
					return Err(CallError::Denied);
				}
				let (session, owner) =
					self.profile_session().ok_or(CallError::Domain(Error::NotConnected))?;
				let storage = self.connection.platform.as_ref();
				let guard = self.connection.services.profile_state_gate.lock().await;
				let disclosure = read_disclosure(storage, owner).await.map_err(unknown)?;
				if self.accounts.holder().require_current_session(&session).is_err() {
					return Err(CallError::Domain(Error::NotConnected));
				}
				if let Some(disclosure) = disclosure {
					if disclosure.product_id != self.connection.product_id().as_str() {
						return Err(CallError::Domain(Error::NotDiscloser));
					}
					clear_disclosure(storage, owner).await.map_err(unknown)?;
					drop(guard);
					self.profile_changed(&session, owner);
				}
				Ok(())
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "profile.present_contact"))]
	async fn present_contact(
		&self,
		_cx: &CallContext,
		request: HostProfilePresentContactRequest,
	) -> Result<HostProfilePresentContactResponse, CallError<HostProfilePresentContactError>> {
		let legacy = request.version() == 1;
		version(request)
			.exec(|request| async move {
				use latest::{HostProfilePresentContactError as Error, ProfileContact};
				let platform = self.profile_platform()?;
				let (session, owner) =
					self.profile_session().ok_or(CallError::Domain(Error::NotConnected))?;
				let cache = &self.connection.services.contact_handle_cache;
				let generation = cache.generation();
				let peer = match request.contact {
					ProfileContact::Peer { peer_identity } => peer_identity,
					ProfileContact::Handle { handle } => {
						let resolved = self.resolve_profile_handles(&[handle.bytes]).await;
						let Some(account) = resolved
							.ok()
							.and_then(|mut resolved| resolved.pop())
							.and_then(|(_, account)| account)
						else {
							return Ok(());
						};
						account
					},
				};
				let storage = self.connection.platform.as_ref();
				let product_id = self.connection.product_id().as_str();
				let received = if legacy {
					received_app_reference(storage, owner, product_id, &peer).await
				} else {
					received_reference(storage, owner, product_id, &peer).await
				};
				let received = match received {
					Ok(received) => received,
					Err(reason) if legacy => {
						return Err(CallError::Domain(Error::Unknown { reason }));
					},
					Err(_) => return Ok(()),
				};
				let shared = match received.and_then(|received| {
					received.reference.map(|reference| SharedContactProfile {
						reference,
						shared_at: received.timestamp,
					})
				}) {
					Some(shared) if is_screened_profile_reference(&shared.reference) => {
						Some(shared)
					},
					Some(_) if legacy => return Err(CallError::Domain(Error::InvalidReference)),
					Some(_) => return Ok(()),
					None if legacy => return Err(CallError::Domain(Error::NotShared)),
					None => None,
				};
				let username = self.profile_contact_username(&session, peer).await;
				if self.accounts.holder().require_current_session(&session).is_err() ||
					(matches!(request.contact, ProfileContact::Handle { .. }) &&
						cache.generation() != generation)
				{
					return Ok(());
				}
				let result = platform
					.present_contact_profile(
						&self.connection.product,
						PresentedContactProfile { shared, peer_identity: peer, username },
					)
					.await;
				// Only the legacy method can reveal the result, and it never reads personal grants.
				if legacy {
					result.map_err(|error| {
						CallError::Domain(match error {
							latest::HostProfilePresentError::InvalidReference => {
								Error::InvalidReference
							},
							latest::HostProfilePresentError::Unknown { reason } => {
								Error::Unknown { reason }
							},
						})
					})?;
				}
				Ok(())
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "profile.place_contact_avatars"))]
	async fn place_contact_avatars(
		&self,
		_cx: &CallContext,
		request: HostProfilePlaceContactAvatarsRequest,
	) -> Result<
		HostProfilePlaceContactAvatarsResponse,
		CallError<HostProfilePlaceContactAvatarsError>,
	> {
		version(request)
			.exec(|request| async move {
				use latest::HostProfilePlaceContactAvatarsError as Error;
				if self.connection.product.execution_kind != ExecutableKind::App {
					return Err(CallError::Denied);
				}
				let platform = self.profile_platform()?;
				avatars::validate(&request)
					.map_err(|reason| CallError::Domain(Error::Unknown { reason }))?;
				let connection = &self.connection;
				let placement = connection
					.services
					.contact_avatars
					.for_runtime(connection.core_instance, || {
						avatars::ContactAvatarPlacement::new(platform, connection)
					});
				let Some((session, owner)) = self.profile_session() else {
					placement.clear().await;
					return Err(CallError::Domain(Error::NotConnected));
				};
				let key = request
					.slots
					.iter()
					.any(|slot| matches!(slot.contact, latest::ProfileContact::Handle { .. }))
					.then(|| self.accounts.contact_handle_key(&session).ok())
					.flatten();
				let accounts = Arc::downgrade(self.accounts.holder());
				let is_current = move || {
					accounts.upgrade().is_some_and(|accounts| {
						accounts.require_current_session(&session).is_ok()
					})
				};
				placement
					.place(
						owner,
						request,
						avatars::PlacementAuthority { key, is_current: Box::new(is_current) },
					)
					.await
					.map_err(CallError::Domain)
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "profile.own_status"))]
	async fn own_status(
		&self,
		_cx: &CallContext,
		request: HostProfileOwnStatusRequest,
	) -> Result<HostProfileOwnStatusResponse, CallError<HostProfileOwnStatusError>> {
		version(request)
			.exec(|()| async move {
				use latest::HostProfileOwnStatusError as Error;
				let (session, owner) =
					self.profile_session().ok_or(CallError::Domain(Error::NotConnected))?;
				let disclosure = read_disclosure(self.connection.platform.as_ref(), owner)
					.await
					.map_err(|reason| CallError::Domain(Error::Unknown { reason }))?;
				if self.accounts.holder().require_current_session(&session).is_err() {
					return Err(CallError::Domain(Error::NotConnected));
				}
				if disclosure
					.as_ref()
					.is_some_and(|disclosure| !is_screened_profile_reference(&disclosure.reference))
				{
					return Err(CallError::Domain(Error::Unknown {
						reason: "stored profile disclosure is invalid".into(),
					}));
				}
				Ok(latest::HostProfileOwnStatusResponse { configured: disclosure.is_some() })
			})
			.await
	}

	#[instrument(skip_all, fields(runtime.method = "profile.present_own"))]
	async fn present_own(
		&self,
		_cx: &CallContext,
		request: HostProfilePresentOwnRequest,
	) -> Result<HostProfilePresentOwnResponse, CallError<HostProfilePresentOwnError>> {
		version(request)
			.exec(|()| async move {
				use latest::HostProfilePresentOwnError as Error;
				let platform = self.profile_platform()?;
				let (session, owner) =
					self.profile_session().ok_or(CallError::Domain(Error::NotConnected))?;
				let disclosure = read_disclosure(self.connection.platform.as_ref(), owner)
					.await
					.map_err(|reason| CallError::Domain(Error::Unknown { reason }))?;
				if self.accounts.holder().require_current_session(&session).is_err() {
					return Err(CallError::Domain(Error::NotConnected));
				}
				let reference = disclosure
					.map(|disclosure| disclosure.reference)
					.ok_or(CallError::Domain(Error::NotConfigured))?;
				if !is_screened_profile_reference(&reference) {
					return Err(CallError::Domain(Error::InvalidReference));
				}
				platform
					.present_profile(
						&self.connection.product,
						latest::HostProfilePresentRequest { reference },
					)
					.await
					.map_err(|error| {
						CallError::Domain(match error {
							latest::HostProfilePresentError::InvalidReference => {
								Error::InvalidReference
							},
							latest::HostProfilePresentError::Unknown { reason } => {
								Error::Unknown { reason }
							},
						})
					})
			})
			.await
	}
}
