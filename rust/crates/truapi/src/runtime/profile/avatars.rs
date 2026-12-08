//! Avatars the host draws over a chat product: its contacts' and the signed-in
//! user's own.
//!
//! A product says where it draws each contact's avatar, by identity or handle, and
//! optionally where it draws the user's own. The core fills in the reference
//! each contact shared, and the user's own disclosure, and hands the host only
//! the avatars it can draw. The product gets the same answer whoever shared, and
//! nothing about a slot is logged, so it cannot learn who shared a profile.
//!
//! The placement is kept per product connection, so a contact who shares or
//! withdraws later, or the user disclosing or retracting their own, appears or
//! disappears without the product sending it again.

use std::{
	collections::{HashMap, HashSet},
	sync::{
		Arc, Mutex, Weak,
		atomic::{AtomicBool, Ordering},
	},
};

use crate::platform::{PlacedAvatar, PlacedAvatars, Platform, ProductContext, ProfilePlatform};
use tracing::debug;
use truapi::latest::{
	ContactAvatarSlot, HostProfilePlaceContactAvatarsError, HostProfilePlaceContactAvatarsRequest,
	ProfileContact,
};

use super::{ProfileOwner, api::is_screened_profile_reference, read_disclosure, read_received};
use crate::{
	Spawner,
	runtime::{ProductConnection, contacts::ContactHandleKey, resolve_contact_accounts},
};

/// Most avatars one placement may hold: a screenful of list rows and a header.
const MAX_SLOTS: usize = 64;
/// Longest surface side, in surface units.
const MAX_SURFACE_SIDE: u32 = 16384;
/// Longest avatar side, in surface units.
const MAX_AVATAR_SIDE: u32 = 1024;

/// Why a placement is malformed, if it is. Only input the product controls is
/// judged here, never what any contact shared.
pub(crate) fn validate(request: &HostProfilePlaceContactAvatarsRequest) -> Result<(), String> {
	let surface = 1..=MAX_SURFACE_SIDE;
	if !surface.contains(&request.surface_width) || !surface.contains(&request.surface_height) {
		return Err(format!("surface sides must be 1 to {MAX_SURFACE_SIDE}"));
	}
	if request.slots.len() > MAX_SLOTS {
		return Err(format!("at most {MAX_SLOTS} contact avatars may be placed"));
	}
	let mut seen = HashSet::with_capacity(request.slots.len() + usize::from(request.own.is_some()));
	let own = request.own.iter().map(|own| (own.slot, own.rect));
	for (slot, rect) in own.chain(request.slots.iter().map(|slot| (slot.slot, slot.rect))) {
		if rect.width != rect.height || !(1..=MAX_AVATAR_SIDE).contains(&rect.width) {
			return Err(format!("avatar {slot} must be square and 1 to {MAX_AVATAR_SIDE} a side"));
		}
		if !seen.insert(slot) {
			return Err(format!("avatar slot {slot} is placed twice"));
		}
	}
	Ok(())
}

/// One product connection's placement.
pub(crate) struct ContactAvatarPlacement {
	platform: Arc<dyn ProfilePlatform>,
	storage: Arc<dyn Platform>,
	product: ProductContext,
	connection: Weak<ProductConnection>,
	/// Held across each draw, so the host sees the connection's placements in
	/// the order they were made.
	state: futures::lock::Mutex<PlacementState>,
	closed: AtomicBool,
}

struct RememberedPlacement {
	owner: ProfileOwner,
	request: HostProfilePlaceContactAvatarsRequest,
	authority: PlacementAuthority,
	generation: u64,
}

pub(super) struct PlacementAuthority {
	pub key: Option<ContactHandleKey>,
	pub is_current: Box<dyn Fn() -> bool + Send + Sync>,
}

#[derive(Default)]
struct PlacementState {
	/// The last non-empty placement and the wallet it was drawn for.
	placed: Option<RememberedPlacement>,
}

impl ContactAvatarPlacement {
	pub(crate) fn new(
		platform: Arc<dyn ProfilePlatform>,
		connection: &Arc<ProductConnection>,
	) -> Self {
		Self {
			platform,
			storage: connection.platform.clone(),
			product: connection.product.clone(),
			connection: Arc::downgrade(connection),
			state: futures::lock::Mutex::new(PlacementState::default()),
			closed: AtomicBool::new(false),
		}
	}

	/// Replace the placement and draw it for `owner`. Only the host's own
	/// `Unsupported` and an unreadable store fail; whatever was drawn, the
	/// answer is `Ok`.
	pub(super) async fn place(
		&self,
		owner: ProfileOwner,
		request: HostProfilePlaceContactAvatarsRequest,
		authority: PlacementAuthority,
	) -> Result<(), HostProfilePlaceContactAvatarsError> {
		let generation = self
			.connection
			.upgrade()
			.map_or(0, |connection| connection.services.contact_handle_cache.generation());
		let mut state = self.state.lock().await;
		if self.closed.load(Ordering::Acquire) {
			return Ok(());
		}
		self.draw(owner, &request, &authority).await?;
		if request.own.is_some() || !request.slots.is_empty() {
			state.placed = Some(RememberedPlacement { owner, request, authority, generation });
		} else {
			state.placed = None;
		}
		Ok(())
	}

	/// Forget the placement and clear what the host drew for it.
	pub(crate) async fn clear(&self) {
		let mut state = self.state.lock().await;
		self.clear_drawn(&mut state).await;
	}

	/// Clear what the host drew and draw nothing for this connection again.
	async fn close(&self) {
		let mut state = self.state.lock().await;
		self.closed.store(true, Ordering::Release);
		self.clear_drawn(&mut state).await;
	}

	async fn session_changed(&self, generation: u64) {
		let mut state = self.state.lock().await;
		if state.placed.as_ref().is_some_and(|placed| placed.generation < generation) {
			self.clear_drawn(&mut state).await;
		}
	}

	async fn clear_drawn(&self, state: &mut PlacementState) {
		let Some(RememberedPlacement { request, .. }) = state.placed.take() else {
			return;
		};
		let (surface_width, surface_height) = (request.surface_width, request.surface_height);
		let cleared = PlacedAvatars { surface_width, surface_height, avatars: Vec::new() };
		if let Err(error) = self.platform.place_contact_avatars(&self.product, cleared).await {
			debug!(?error, "host could not clear contact avatars");
		}
	}

	/// Draw the placement again after what `owner`'s contacts shared, or what
	/// `owner` disclosed, changed.
	async fn redraw(&self, owner: ProfileOwner) {
		let state = self.state.lock().await;
		let Some(RememberedPlacement { owner: placed_for, request, authority, .. }) =
			state.placed.as_ref()
		else {
			return;
		};
		if *placed_for != owner {
			return;
		}
		if let Err(error) = self.draw(owner, request, authority).await {
			debug!(?error, "contact avatars were not redrawn");
		}
	}

	async fn contacts_changed(&self) {
		let state = self.state.lock().await;
		let Some(RememberedPlacement { owner, request, authority, .. }) = state.placed.as_ref()
		else {
			return;
		};
		if request
			.slots
			.iter()
			.any(|slot| matches!(slot.contact, ProfileContact::Handle { .. }))
		{
			let _ = self
				.platform
				.place_contact_avatars(
					&self.product,
					PlacedAvatars {
						surface_width: request.surface_width,
						surface_height: request.surface_height,
						avatars: Vec::new(),
					},
				)
				.await;
			if let Err(error) = self.draw(*owner, request, authority).await {
				debug!(?error, "contact avatars were not redrawn");
			}
		}
	}

	async fn draw(
		&self,
		owner: ProfileOwner,
		request: &HostProfilePlaceContactAvatarsRequest,
		authority: &PlacementAuthority,
	) -> Result<(), HostProfilePlaceContactAvatarsError> {
		let unknown = |reason| HostProfilePlaceContactAvatarsError::Unknown { reason };
		let current = || !self.closed.load(Ordering::Acquire) && (authority.is_current)();
		let mut own_avatar = None;
		if current() &&
			let Some(own) = request.own
		{
			let disclosure =
				read_disclosure(self.storage.as_ref(), owner).await.map_err(unknown)?;
			if let Some(disclosure) =
				disclosure.filter(|disclosure| is_screened_profile_reference(&disclosure.reference))
			{
				own_avatar = Some(PlacedAvatar {
					slot: own.slot,
					rect: own.rect,
					clip: own.clip,
					reference: disclosure.reference,
					// A newer disclosure revision refreshes the host's cached profile.
					shared_at: disclosure.revision,
				});
			}
		}
		let mut avatars = if current() {
			self.drawable(owner, &request.slots, authority).await.map_err(unknown)?
		} else {
			Vec::new()
		};
		if let Some(own_avatar) = own_avatar {
			avatars.push(own_avatar);
		}
		if !current() {
			avatars.clear();
		}
		let (surface_width, surface_height) = (request.surface_width, request.surface_height);
		let placed = PlacedAvatars { surface_width, surface_height, avatars };
		match self.platform.place_contact_avatars(&self.product, placed).await {
			Ok(()) => Ok(()),
			Err(HostProfilePlaceContactAvatarsError::Unsupported) => {
				Err(HostProfilePlaceContactAvatarsError::Unsupported)
			},
			// Any other host failure could depend on which avatars it was
			// given, so the product is not told of it.
			Err(error) => {
				debug!(?error, "host could not draw contact avatars");
				Ok(())
			},
		}
	}

	/// The slots whose contact currently shares a profile with this product's
	/// user, each with that contact's reference and when it was shared.
	async fn drawable(
		&self,
		owner: ProfileOwner,
		slots: &[ContactAvatarSlot],
		authority: &PlacementAuthority,
	) -> Result<Vec<PlacedAvatar>, String> {
		if slots.is_empty() {
			return Ok(Vec::new());
		}
		let shared: HashMap<[u8; 32], (String, u64)> =
			read_received(self.storage.as_ref(), owner, self.product.product_id.as_str())
				.await?
				.into_iter()
				.filter_map(|received| {
					let reference = received.reference?;
					is_screened_profile_reference(&reference)
						.then_some((received.peer_identity, (reference, received.timestamp)))
				})
				.collect();
		let requested: Vec<[u8; 32]> = slots
			.iter()
			.filter_map(|slot| match slot.contact {
				ProfileContact::Handle { handle } => Some(handle.bytes),
				ProfileContact::Peer { .. } => None,
			})
			.collect();
		let connection = self.connection.upgrade();
		let services = connection.as_ref().map(|connection| &connection.services);
		let generation = services.map(|services| services.contact_handle_cache.generation());
		let mut resolved = Vec::new();
		if !requested.is_empty() &&
			let (Some(connection), Some(key)) = (connection.as_ref(), authority.key.as_ref()) &&
			let Some(platform) = connection
				.contacts_platform
				.clone()
				.or_else(|| connection.services.contacts_platform())
		{
			resolved =
				resolve_contact_accounts(&connection.services, platform.as_ref(), key, &requested)
					.await
					.unwrap_or_default();
		}
		let handles_current = services
			.is_some_and(|services| generation == Some(services.contact_handle_cache.generation()));
		Ok(slots
			.iter()
			.filter_map(|slot| {
				let identity = match slot.contact {
					ProfileContact::Peer { peer_identity } => peer_identity,
					ProfileContact::Handle { handle } if handles_current => {
						resolved.iter().find(|(requested, _)| *requested == handle.bytes)?.1?
					},
					ProfileContact::Handle { .. } => return None,
				};
				shared.get(&identity).map(|(reference, shared_at)| PlacedAvatar {
					slot: slot.slot,
					rect: slot.rect,
					clip: slot.clip,
					reference: reference.clone(),
					shared_at: *shared_at,
				})
			})
			.collect())
	}
}

/// Every live product connection's placement, by product runtime.
#[derive(Default)]
pub(crate) struct ContactAvatarPlacements {
	by_runtime: Mutex<HashMap<u64, Arc<ContactAvatarPlacement>>>,
}

impl ContactAvatarPlacements {
	/// The placement of product runtime `runtime`, made on first use.
	pub(crate) fn for_runtime(
		&self,
		runtime: u64,
		make: impl FnOnce() -> ContactAvatarPlacement,
	) -> Arc<ContactAvatarPlacement> {
		self.by_runtime
			.lock()
			.expect("contact avatar placements mutex poisoned")
			.entry(runtime)
			.or_insert_with(|| Arc::new(make()))
			.clone()
	}

	/// Clear what the host drew for product runtime `runtime` and forget it.
	pub(crate) fn release(&self, runtime: u64, spawner: &Spawner) {
		let Some(placement) = self
			.by_runtime
			.lock()
			.expect("contact avatar placements mutex poisoned")
			.remove(&runtime)
		else {
			return;
		};
		placement.closed.store(true, Ordering::Release);
		spawner.spawn(async move { placement.close().await });
	}

	/// Clear the preceding session's placements without erasing newer draws.
	pub(crate) fn session_changed(&self, generation: u64, spawner: &Spawner) {
		let placements: Vec<_> = self
			.by_runtime
			.lock()
			.expect("contact avatar placements mutex poisoned")
			.values()
			.cloned()
			.collect();
		if placements.is_empty() {
			return;
		}
		spawner.spawn(async move {
			for placement in placements {
				placement.session_changed(generation).await;
			}
		});
	}

	/// Redraw every placement `product_id` holds for `owner`, after what that
	/// product's contacts shared changed.
	pub(crate) fn redraw(&self, owner: ProfileOwner, product_id: &str, spawner: &Spawner) {
		let placements = self
			.by_runtime
			.lock()
			.expect("contact avatar placements mutex poisoned")
			.values()
			.filter(|placement| placement.product.product_id.as_str() == product_id)
			.cloned()
			.collect::<Vec<_>>();
		if placements.is_empty() {
			return;
		}
		spawner.spawn(async move {
			for placement in placements {
				placement.redraw(owner).await;
			}
		});
	}

	/// Redraw every placement for `owner` after their own disclosed profile
	/// changed. Any product may draw the user's own avatar, so every
	/// placement is redrawn, not only the discloser's.
	pub(crate) fn redraw_owner(&self, owner: ProfileOwner, spawner: &Spawner) {
		let placements = self
			.by_runtime
			.lock()
			.expect("contact avatar placements mutex poisoned")
			.values()
			.cloned()
			.collect::<Vec<_>>();
		if placements.is_empty() {
			return;
		}
		spawner.spawn(async move {
			for placement in placements {
				placement.redraw(owner).await;
			}
		});
	}

	/// Re-resolve handle placements after the host removes or blocks contacts.
	pub fn contacts_changed(&self, spawner: &Spawner) {
		let placements = self
			.by_runtime
			.lock()
			.expect("contact avatar placements mutex poisoned")
			.values()
			.cloned()
			.collect::<Vec<_>>();
		if placements.is_empty() {
			return;
		}
		spawner.spawn(async move {
			for placement in placements {
				placement.contacts_changed().await;
			}
		});
	}
}
