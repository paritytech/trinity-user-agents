// SPDX-License-Identifier: AGPL-3.0-only
//! Native Chat profile relays and the bootstrap into the direct host channel.

use super::*;
use crate::{
	host_core::ConnectionAdapters,
	platform::ProductContext,
	runtime::{
		HostRole, ProductRuntimeHost, SigningHost,
		signing_host::{LocalActivation, WalletAccountHolder},
	},
	test_support::{RecordingAvatarHost, wait_until},
};
use truapi::api::Profile;

async fn active_avatar_fixture() -> (Fixture, Arc<SigningHost>) {
	let mut fixture = Fixture::new();
	let authority = SigningHost::new(fixture.context.services.clone());
	authority
		.activate_local_session(RootEntropy::new(fixture.context.entropy.secret_bytes()))
		.await
		.unwrap();
	fixture.context.session = authority.accounts().current_session().unwrap();
	(fixture, authority)
}

fn avatar_runtime(
	fixture: &Fixture,
	authority: Arc<SigningHost>,
	product: &str,
) -> (ProductRuntimeHost<WalletAccountHolder>, Arc<RecordingAvatarHost>) {
	let services = fixture.context.services.clone();
	let host = Arc::new(RecordingAvatarHost::default());
	let mut adapters = ConnectionAdapters::from_services(&services);
	adapters.profile_platform = Some(host.clone());
	let runtime = ProductRuntimeHost::from_services(
		services,
		adapters,
		authority.accounts().clone(),
		authority,
		ProductContext::new(ProductId::for_test(product)),
	);
	(runtime, host)
}

/// Both hosts swap devices when a chat is accepted, so a contact's own swap
/// can land while ours is still unacknowledged. That must not lose ours: the
/// contact becomes ready once every device it then lists has acknowledged.
#[test]
fn a_contacts_device_change_keeps_our_pending_swap() {
	block_on(async {
		for acknowledged_first in [false, true] {
			let fixture = Fixture::new();
			let actor = fixture.actor().await;
			let registry = NativeChatRegistry::default();
			let identity = IdentityFixture::new();
			let peer = DeviceFixture::new(1);
			let second = DeviceFixture::new(2);
			seed_peer(&actor, &identity, &[&peer]).await;
			let swap = [
				wire::encode_device_added_message(
					"own-device",
					fixture.timestamp,
					&actor.public.account_id,
					&actor.public.chat_public_key,
				)
				.unwrap(),
				wire::encode_device_removed_message(
					"legacy-device",
					fixture.timestamp,
					&actor.legacy_account,
				)
				.unwrap(),
			];
			actor
				.prepare(
					&fixture.context,
					identity.account,
					HostNativeChatRoute::Device,
					wire::encode_transport_request_plaintext("retire-legacy", &swap).unwrap(),
				)
				.await
				.unwrap();
			let ready =
				|| async { actor.store.read(|state| state.peers[0].ready()).await.unwrap() };
			let acknowledge = |device: &DeviceFixture| {
				acknowledgment(&actor, &identity, device, "retire-legacy", false)
			};
			let contacts_device_change = native_packet(
				&actor,
				&identity,
				&peer,
				&wire::encode_transport_request_plaintext(
					"peer-device",
					&[wire::encode_device_added_message(
						"second-device",
						fixture.timestamp,
						&second.account(),
						&second.public_key(),
					)
					.unwrap()],
				)
				.unwrap(),
				false,
				false,
			);

			if acknowledged_first {
				actor
					.open_statement(&fixture.context, &registry, acknowledge(&peer))
					.await
					.unwrap();
				assert!(ready().await, "the only device acknowledged");
			}
			actor
				.open_statement(&fixture.context, &registry, contacts_device_change)
				.await
				.unwrap();
			if !acknowledged_first {
				actor
					.open_statement(&fixture.context, &registry, acknowledge(&peer))
					.await
					.unwrap();
			}
			assert!(!ready().await, "the contact's new device has not acknowledged yet");
			actor
				.open_statement(&fixture.context, &registry, acknowledge(&second))
				.await
				.unwrap();
			assert!(ready().await, "every device the contact lists has acknowledged");
		}
	});
}

/// A snapshot written before frames were ordered carried watermarks without a
/// timestamp or withdrawal marker. It still opens, keeps everything else, and
/// the next publish sends the disclosure again.
#[test]
fn a_snapshot_with_legacy_profile_watermarks_opens_and_resends() {
	block_on(async {
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		seed_peer(&actor, &identity, &[&DeviceFixture::new(1)]).await;
		disclose_for(&fixture).await;
		assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
		actor
			.store
			.update(|state| {
				let current = state.encode();
				let reopened = State::decode(&mut current.as_slice()).unwrap();
				assert_eq!(
					reopened.profile_shared.len(),
					1,
					"the current layout keeps its watermarks"
				);

				// The same state with its watermarks in the legacy layout.
				let trailing = state.profile_shared.encode();
				let mut legacy = current[..current.len() - trailing.len() - 4].to_vec();
				legacy.extend(
					state
						.profile_shared
						.iter()
						.map(|watermark| {
							(
								watermark.peer,
								watermark.digest.expect("a disclosure was sent"),
								watermark.discloser_product_id.clone(),
							)
						})
						.collect::<Vec<_>>()
						.encode(),
				);
				let mut input = legacy.as_slice();
				let decoded = State::decode(&mut input).unwrap();
				assert!(input.is_empty());
				assert!(decoded.profile_shared.is_empty());
				assert_eq!(decoded.peers.len(), state.peers.len());
				assert_eq!(decoded.outbox.len(), state.outbox.len());
				assert_eq!(
					(decoded.secret.0, decoded.index, decoded.last_expiry),
					(state.secret.0, state.index, state.last_expiry)
				);
				assert!(!decoded.boundary.legacy_pending);

				let mut corrupt = legacy.clone();
				corrupt.push(0);
				assert!(State::decode(&mut corrupt.as_slice()).is_err());

				*state = decoded;
				Ok(())
			})
			.await
			.unwrap();
		assert!(
			actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"the contact is sent the disclosure again"
		);
		let view = actor.public_view(&fixture.context, vec![]).await.unwrap();
		assert_eq!(view.prepared.len(), 1, "one reference, not two");
	});
}

/// A snapshot written before lapsed frames were resent carried watermarks with
/// no attempt count. They open as one attempt that did not lapse, so the
/// contact is not sent the same disclosure again.
#[test]
fn a_snapshot_with_single_attempt_profile_watermarks_keeps_them() {
	block_on(async {
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		seed_peer(&actor, &identity, &[&DeviceFixture::new(1)]).await;
		disclose_for(&fixture).await;
		assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
		actor
			.store
			.update(|state| {
				let current = state.encode();
				let trailing = state.profile_shared.encode();
				let mut single = current[..current.len() - trailing.len() - 4].to_vec();
				single.extend(
					state
						.profile_shared
						.iter()
						.map(|watermark| {
							(
								watermark.peer,
								watermark.digest,
								watermark.discloser_product_id.clone(),
								watermark.timestamp,
							)
						})
						.collect::<Vec<_>>()
						.encode(),
				);
				let mut input = single.as_slice();
				let decoded = State::decode(&mut input).unwrap();
				assert!(input.is_empty());
				assert_eq!(decoded.profile_shared.len(), 1);
				assert!(
					decoded.profile_shared == state.profile_shared,
					"kept as one attempt that has not lapsed"
				);
				assert_eq!(decoded.outbox.len(), state.outbox.len());
				*state = decoded;
				Ok(())
			})
			.await
			.unwrap();
		assert!(
			!actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"the contact is not sent it again"
		);
	});
}

const PROFILE_REFERENCE: &str = "seity-contacts:v1:5c9584ba6e565351723d57394780b31b4c2156123e1269c4724ae5f01258bb535c9584ba6e565351723d57394780b31b4c2156123e1269c4724ae5f01258bb53";

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
	haystack.windows(needle.len()).any(|window| window == needle)
}

#[test]
fn a_disclosed_profile_reference_is_sealed_once_per_peer_and_withdrawn_on_retract() {
	block_on(async {
		use crate::runtime::profile::{Disclosure, clear_disclosure, write_disclosure};
		let fixture = Fixture::new();
		let owner = profile::profile_owner(&fixture.context);
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		let peer = DeviceFixture::new(1);
		seed_peer(&actor, &identity, &[&peer]).await;
		let profile_entries = |state: &State| {
			state
				.outbox
				.iter()
				.filter(|entry| matches!(entry.kind, OutgoingKind::ProfileReference(_)))
				.count()
		};

		assert!(
			!actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"nothing disclosed, nothing sent"
		);

		write_disclosure(
			fixture.platform.as_ref(),
			owner,
			&Disclosure {
				product_id: "seity.dot".into(),
				reference: PROFILE_REFERENCE.into(),
				revision: 1,
				all_chat_apps: true,
				app_products: Vec::new(),
				contacts: Vec::new(),
			},
		)
		.await
		.unwrap();
		assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
		let view = actor.public_view(&fixture.context, vec![]).await.unwrap();
		assert_eq!(view.prepared.len(), 1, "one opaque statement for the product to submit");
		assert_eq!(view.prepared[0].peer_identity, identity.account);
		assert!(view.prepared[0].requires_ack);
		let first_request = view.prepared[0].request_id.clone();
		let predicted = actor
			.store
			.read(|state| {
				let watermark = &state.profile_shared[0];
				hash(
					&(identity.account, "seity.dot", Some(PROFILE_REFERENCE), watermark.timestamp)
						.encode(),
				)
			})
			.await
			.unwrap();
		assert_ne!(
			first_request,
			format!("profile-{}", hex::encode(&predicted[..8])),
			"the public request id must not be an offline reference oracle"
		);
		assert!(
			!contains(&view.prepared[0].statement.encode(), PROFILE_REFERENCE.as_bytes()),
			"the product carries ciphertext, never the reference"
		);
		assert!(
			!actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"the watermark stops a second send of the same disclosure"
		);

		write_disclosure(
			fixture.platform.as_ref(),
			owner,
			&Disclosure {
				product_id: "seity.dot".into(),
				reference: format!("{PROFILE_REFERENCE}ff"),
				revision: 1,
				all_chat_apps: true,
				app_products: Vec::new(),
				contacts: Vec::new(),
			},
		)
		.await
		.unwrap();
		assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
		assert_eq!(
			actor.store.read(profile_entries).await.unwrap(),
			1,
			"a replacement supersedes the queued disclosure"
		);

		clear_disclosure(fixture.platform.as_ref(), owner).await.unwrap();
		assert!(
			actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"a holder is sent the withdrawal"
		);
		assert!(
			actor
				.store
				.read(|state| state
					.profile_shared
					.iter()
					.all(|watermark| watermark.digest.is_none()))
				.await
				.unwrap(),
			"the withdrawal is remembered, not forgotten"
		);
		assert!(
			!actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"a withdrawal is sent once"
		);

		// Disclosing the first reference again is a new message, not a replay
		// of the first one, which the peer's host would refuse as a conflict.
		write_disclosure(
			fixture.platform.as_ref(),
			owner,
			&Disclosure {
				product_id: "seity.dot".into(),
				reference: PROFILE_REFERENCE.into(),
				revision: 1,
				all_chat_apps: true,
				app_products: Vec::new(),
				contacts: Vec::new(),
			},
		)
		.await
		.unwrap();
		assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
		let view = actor.public_view(&fixture.context, vec![]).await.unwrap();
		assert_eq!(view.prepared.len(), 1);
		assert_ne!(view.prepared[0].request_id, first_request);
		let redisclosed_from = view.prepared[0].request_id.clone();
		assert!(
			!actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"an automatic publish does not resend the revision already sent"
		);

		// The user updates what contacts see: the same reference, a new
		// disclose call. Every ready peer is sent a fresh frame.
		write_disclosure(
			fixture.platform.as_ref(),
			owner,
			&Disclosure {
				product_id: "seity.dot".into(),
				reference: PROFILE_REFERENCE.into(),
				revision: 2,
				all_chat_apps: true,
				app_products: Vec::new(),
				contacts: Vec::new(),
			},
		)
		.await
		.unwrap();
		assert!(
			actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"a new disclose of the same reference starts a new round"
		);
		let view = actor.public_view(&fixture.context, vec![]).await.unwrap();
		assert_eq!(view.prepared.len(), 1);
		assert_ne!(view.prepared[0].request_id, redisclosed_from);
		assert!(
			actor
				.store
				.read(|state| state.profile_shared.iter().all(|watermark| watermark.attempts == 1))
				.await
				.unwrap(),
			"the new round starts its attempts afresh"
		);
		assert!(
			!actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"and is sent once"
		);
	});
}

#[test]
fn profile_delivery_tracks_the_contacts_current_device_roster() {
	block_on(async {
		for acknowledged in [false, true] {
			let fixture = Fixture::new();
			set_product_grants(
				&fixture.platform,
				PRODUCT,
				crate::platform::PermissionAuthorizationStatus::Authorized,
			)
			.await;
			let actor = fixture.actor().await;
			let identity = IdentityFixture::new();
			let old = DeviceFixture::new(1);
			let new = DeviceFixture::new(2);
			seed_peer(&actor, &identity, &[&old]).await;
			crate::runtime::profile::write_disclosure(
				fixture.platform.as_ref(),
				profile::profile_owner(&fixture.context),
				&crate::runtime::profile::Disclosure {
					product_id: "seity.dot".into(),
					reference: PROFILE_REFERENCE.into(),
					revision: 1,
					all_chat_apps: true,
					app_products: Vec::new(),
					contacts: Vec::new(),
				},
			)
			.await
			.unwrap();
			assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
			let previous = actor.public_view(&fixture.context, vec![]).await.unwrap().prepared[0]
				.request_id
				.clone();
			let account = identity.account;
			let replacement = DeviceRecord {
				account: new.account(),
				key: Some(new.public_key()),
				active: true,
				timestamp: fixture.timestamp,
				message_id: "device-handover".into(),
			};
			actor
				.store
				.update(move |state| {
					if acknowledged {
						state.outbox.retain(|entry| entry.kind.profile_scope().is_none());
					}
					let peer = state.peer_mut(&account)?;
					peer.revocation_acks = vec![replacement.account];
					peer.devices = vec![replacement];
					peer.revision += 1;
					Ok(())
				})
				.await
				.unwrap();
			assert!(
				actor.public_view(&fixture.context, vec![]).await.unwrap().prepared.is_empty(),
				"no statement sealed to the revoked device can still reach the product"
			);
			assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
			let prepared = actor.public_view(&fixture.context, vec![]).await.unwrap().prepared;
			assert_eq!(prepared.len(), 1);
			assert_ne!(prepared[0].request_id, previous);
			let wire::V2StatementTransportData::MultiRequest(sealed) =
				open_output(&actor, &identity, &prepared[0].statement, false, false)
			else {
				panic!("profile must use authenticated multi-device transport")
			};
			assert_eq!(
				sealed
					.devices_info
					.iter()
					.map(|device| device.statement_account_id)
					.collect::<Vec<_>>(),
				vec![new.account()]
			);
			let opened = open_body(&actor, &new, &sealed.encrypted_request, &sealed.devices_info);
			assert!(contains(&opened, PROFILE_REFERENCE.as_bytes()));
		}
	});
}

#[test]
fn a_received_profile_reference_is_kept_by_the_host_and_cut_from_what_the_product_opens() {
	block_on(async {
		use crate::runtime::profile::received_reference;
		let fixture = Fixture::new();
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		let peer = DeviceFixture::new(1);
		seed_peer(&actor, &identity, &[&peer]).await;
		let registry = NativeChatRegistry::default();

		let text = wire::encode_text_message("hello", fixture.timestamp, "hi").unwrap();
		let frame = wire::encode_profile_reference_message(
			"profile-1",
			fixture.timestamp,
			"seity.dot",
			Some(PROFILE_REFERENCE),
		)
		.unwrap();
		let plaintext =
			wire::encode_transport_request_plaintext("incoming-profile", &[frame, text.clone()])
				.unwrap();
		let packet = native_packet(&actor, &identity, &peer, &plaintext, false, false);
		let (opened, _) = actor.open_statement(&fixture.context, &registry, packet).await.unwrap();
		assert_eq!(opened.len(), 1);
		assert!(!contains(&opened[0].plaintext, PROFILE_REFERENCE.as_bytes()));
		let wire::V2StatementTransportData::Request { messages, .. } =
			wire::decode_transport_plaintext(&opened[0].plaintext).unwrap()
		else {
			panic!("the product still receives the request to acknowledge");
		};
		assert_eq!(messages, vec![text], "ordinary content passes through untouched");
		let owner = profile::profile_owner(&fixture.context);
		let held = received_reference(fixture.platform.as_ref(), owner, PRODUCT, &identity.account)
			.await
			.unwrap()
			.expect("the host keeps what the contact disclosed");
		assert_eq!(held.reference.as_deref(), Some(PROFILE_REFERENCE));
		assert_eq!(held.discloser_product_id, "seity.dot");

		open_profile_frame(
			&fixture,
			&actor,
			&identity,
			&peer,
			"incoming-withdrawal",
			fixture.timestamp + 1,
			None,
		)
		.await;
		assert_eq!(
			received_reference(fixture.platform.as_ref(), owner, PRODUCT, &identity.account)
				.await
				.unwrap()
				.and_then(|held| held.reference),
			None
		);
	});
}

#[test]
fn contact_avatars_over_the_product_follow_what_the_contact_shares() {
	block_on(async {
		let (fixture, authority) = active_avatar_fixture().await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		let peer = DeviceFixture::new(1);
		seed_peer(&actor, &identity, &[&peer]).await;
		let (runtime, host) = avatar_runtime(&fixture, authority, PRODUCT);
		let rect = truapi::v01::AvatarRect { x: 16, y: 80, width: 44, height: 44 };
		let clip = truapi::v01::AvatarRect { x: 0, y: 64, width: 360, height: 576 };
		Profile::place_contact_avatars(
			&runtime,
			&truapi::CallContext::default(),
			truapi::versioned::profile::HostProfilePlaceContactAvatarsRequest::V2(
				truapi::v02::HostProfilePlaceContactAvatarsRequest {
					surface_width: 360,
					surface_height: 640,
					own: None,
					slots: vec![truapi::v01::ContactAvatarSlot {
						slot: 7,
						peer_identity: identity.account,
						rect,
						clip,
					}],
				},
			),
		)
		.await
		.unwrap();
		let placed = |avatars| {
			(
				PRODUCT.to_string(),
				crate::platform::PlacedAvatars { surface_width: 360, surface_height: 640, avatars },
			)
		};

		// The product placed the avatar once, before the contact shared; the
		// host redraws it when the reference arrives and when it is withdrawn.
		open_profile_frame(
			&fixture,
			&actor,
			&identity,
			&peer,
			"incoming-profile",
			fixture.timestamp,
			Some(PROFILE_REFERENCE),
		)
		.await;
		let avatar = |shared_at| crate::platform::PlacedAvatar {
			slot: 7,
			rect,
			clip,
			reference: PROFILE_REFERENCE.to_string(),
			shared_at,
		};
		assert_eq!(
			host.wait_for(2),
			vec![placed(Vec::new()), placed(vec![avatar(fixture.timestamp)]),]
		);
		// The contact re-shares the same reference (its record changed): the
		// host is told, with the newer frame's time, so it drops its cache.
		open_profile_frame(
			&fixture,
			&actor,
			&identity,
			&peer,
			"incoming-reshare",
			fixture.timestamp + 1,
			Some(PROFILE_REFERENCE),
		)
		.await;
		assert_eq!(host.wait_for(3)[2], placed(vec![avatar(fixture.timestamp + 1)]));
		open_profile_frame(
			&fixture,
			&actor,
			&identity,
			&peer,
			"incoming-withdrawal",
			fixture.timestamp + 2,
			None,
		)
		.await;
		assert_eq!(host.wait_for(4)[3], placed(Vec::new()));
	});
}

/// Open one statement from `identity` carrying a single profile frame.
async fn open_profile_frame(
	fixture: &Fixture,
	actor: &Arc<NativeChatActor>,
	identity: &IdentityFixture,
	peer: &DeviceFixture,
	request_id: &str,
	timestamp: u64,
	reference: Option<&str>,
) {
	let frame = wire::encode_profile_reference_message(
		&format!("{request_id}-frame"),
		timestamp,
		"seity.dot",
		reference,
	)
	.unwrap();
	let plaintext = wire::encode_transport_request_plaintext(request_id, &[frame]).unwrap();
	let packet = native_packet(actor, identity, peer, &plaintext, false, false);
	actor
		.open_statement(&fixture.context, &NativeChatRegistry::default(), packet)
		.await
		.unwrap();
}

/// The reference the host holds for `identity`, a withdrawal reading as `None`.
async fn held_reference(fixture: &Fixture, identity: &IdentityFixture) -> Option<String> {
	crate::runtime::profile::received_reference(
		fixture.platform.as_ref(),
		profile::profile_owner(&fixture.context),
		PRODUCT,
		&identity.account,
	)
	.await
	.unwrap()
	.and_then(|held| held.reference)
}

#[test]
fn a_withdrawal_opened_before_an_older_disclosure_stays_withdrawn() {
	block_on(async {
		let fixture = Fixture::new();
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		let peer = DeviceFixture::new(1);
		seed_peer(&actor, &identity, &[&peer]).await;

		// The product chooses the order it opens fetched statements in: here
		// the contact's withdrawal first, then the disclosure it withdrew.
		open_profile_frame(
			&fixture,
			&actor,
			&identity,
			&peer,
			"withdrawal",
			fixture.timestamp + 1,
			None,
		)
		.await;
		open_profile_frame(
			&fixture,
			&actor,
			&identity,
			&peer,
			"disclosure",
			fixture.timestamp,
			Some(PROFILE_REFERENCE),
		)
		.await;
		assert_eq!(
			held_reference(&fixture, &identity).await,
			None,
			"the older disclosure cannot return"
		);

		let replacement = format!("{PROFILE_REFERENCE}ff");
		open_profile_frame(
			&fixture,
			&actor,
			&identity,
			&peer,
			"replacement",
			fixture.timestamp + 2,
			Some(&replacement),
		)
		.await;
		assert_eq!(
			held_reference(&fixture, &identity).await,
			Some(replacement.clone()),
			"a later one does"
		);
		// Re-opening the withdrawal changes nothing either.
		open_profile_frame(
			&fixture,
			&actor,
			&identity,
			&peer,
			"withdrawal",
			fixture.timestamp + 1,
			None,
		)
		.await;
		assert_eq!(held_reference(&fixture, &identity).await, Some(replacement));
	});
}

fn filler(peer: [u8; 32], request_id: String, kind: OutgoingKind) -> Outgoing {
	Outgoing {
		peer,
		request_id,
		digest: [0; 32],
		kind,
		roster_revision: 1,
		statement: signed_packet(&DeviceFixture::new(9), [9; 32], false, vec![1]),
		last_attempt: 0,
	}
}

async fn disclose_for(fixture: &Fixture) {
	crate::runtime::profile::write_disclosure(
		fixture.platform.as_ref(),
		profile::profile_owner(&fixture.context),
		&crate::runtime::profile::Disclosure {
			product_id: "seity.dot".into(),
			reference: PROFILE_REFERENCE.into(),
			revision: 1,
			all_chat_apps: true,
			app_products: Vec::new(),
			contacts: Vec::new(),
		},
	)
	.await
	.unwrap();
}

#[test]
fn a_full_outbox_neither_blocks_profile_references_nor_is_blocked_by_them() {
	block_on(async {
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		seed_peer(&actor, &identity, &[&DeviceFixture::new(1)]).await;
		disclose_for(&fixture).await;
		let peer = identity.account;
		actor
			.store
			.update(move |state| {
				for index in 0..MAX_OUTBOX {
					state.queue(filler(
						peer,
						format!("rich-{index}"),
						OutgoingKind::Rich([0; 32]),
					))?;
				}
				assert!(matches!(
					state.queue(filler(peer, "rich-extra".into(), OutgoingKind::Rich([0; 32]))),
					Err(Error::StorageUnavailable)
				));
				Ok(())
			})
			.await
			.unwrap();
		assert!(
			actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"user traffic filling the outbox does not stop the reference"
		);

		// References filling their own budget leave the rest to user traffic.
		actor
			.store
			.update(move |state| {
				state.outbox.retain(|entry| entry.request_id == "rich-0");
				for index in 0..MAX_PROFILE_OUTBOX {
					state.queue(filler(
						[index as u8; 32],
						format!("profile-{index}"),
						OutgoingKind::ProfileReference([0; 32]),
					))?;
				}
				state.queue(filler(peer, "rich-1".into(), OutgoingKind::Rich([0; 32])))
			})
			.await
			.unwrap();
	});
}

#[test]
fn obsolete_roster_profile_references_release_outbox_room() {
	block_on(async {
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		seed_peer(&actor, &identity, &[&DeviceFixture::new(1)]).await;
		disclose_for(&fixture).await;
		actor
			.store
			.update(|state| {
				for index in 0..MAX_PROFILE_OUTBOX {
					state.queue(filler(
						[index as u8; 32],
						format!("obsolete-{index}"),
						OutgoingKind::ProfileReference([0; 32]),
					))?;
				}
				Ok(())
			})
			.await
			.unwrap();
		assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
		actor
			.store
			.read(move |state| {
				assert_eq!(state.outbox_used(true), 1);
				assert!(state.outbox.iter().all(|entry| entry.peer == identity.account));
				assert_eq!(state.profile_shared.len(), 1);
				assert_eq!(state.profile_shared[0].peer, identity.account);
			})
			.await
			.unwrap();
	});
}

#[test]
fn a_reference_with_no_outbox_room_waits_for_a_later_reconcile() {
	block_on(async {
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		seed_peer(&actor, &identity, &[&DeviceFixture::new(1)]).await;
		disclose_for(&fixture).await;
		let peer = identity.account;
		let (revision, disclosure) = crate::runtime::profile::read_disclosure_state(
			fixture.platform.as_ref(),
			profile::profile_owner(&fixture.context),
		)
		.await
		.unwrap();
		let disclosure = disclosure.unwrap();
		let digest = profile::disclosure_digest(&disclosure);
		// Current App shares and Personal withdrawals fill the independent
		// profile budget. Absent peers or old rosters are retired before queueing
		// and therefore cannot exercise backpressure.
		actor
			.store
			.update(move |state| {
				let template = state.peer(&peer)?.clone();
				for index in 0..MAX_PROFILE_OUTBOX / 2 {
					let mut recipient = template.clone();
					recipient.identity = [index as u8; 32];
					for scope in [
						crate::runtime::profile::ProfileScope::App,
						crate::runtime::profile::ProfileScope::Personal,
					] {
						let personal = scope == crate::runtime::profile::ProfileScope::Personal;
						state.queue(filler(
							recipient.identity,
							format!("current-{index}-{scope:?}"),
							if personal {
								OutgoingKind::PersonalProfileReference([0; 32])
							} else {
								OutgoingKind::ProfileReference([0; 32])
							},
						))?;
						state.profile_shared.push(profile::ProfileWatermark {
							peer: recipient.identity,
							scope,
							revision: if personal { revision } else { 0 },
							digest: if personal { None } else { Some(digest) },
							discloser_product_id: disclosure.product_id.clone(),
							timestamp: 1,
							attempts: 1,
							lapsed: false,
							roster_revision: recipient.revision,
						});
					}
					state.peers.push(recipient);
				}
				assert_eq!(state.outbox_used(true), MAX_PROFILE_OUTBOX);
				Ok(())
			})
			.await
			.unwrap();

		assert!(
			!actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"no room is not a failure"
		);
		assert!(
			actor
				.store
				.read(move |state| state
					.profile_shared
					.iter()
					.all(|watermark| watermark.peer != peer))
				.await
				.unwrap(),
			"the peer is left unsent"
		);

		actor
			.store
			.update(|state| {
				state.outbox.clear();
				Ok(())
			})
			.await
			.unwrap();
		assert!(
			actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"a later reconcile sends it"
		);
	});
}

/// A peer host that predates the content type never acknowledges a
/// reference; let its statement lifetime pass.
async fn lapse_profile_references(actor: &Arc<NativeChatActor>) {
	actor
		.store
		.update(|state| {
			for entry in &mut state.outbox {
				entry.statement.expiry = Some(1 << 32);
			}
			Ok(())
		})
		.await
		.unwrap();
}

/// The profile frames a response hands the product, beside whatever else
/// the outbox holds for it.
fn profile_frames(prepared: &[HostNativeChatPrepared]) -> Vec<&HostNativeChatPrepared> {
	prepared
		.iter()
		.filter(|entry| entry.request_id.starts_with("profile-"))
		.collect()
}

#[test]
fn an_unacknowledged_reference_is_resent_a_bounded_number_of_times_per_disclosure() {
	block_on(async {
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		seed_peer(&actor, &identity, &[&DeviceFixture::new(1)]).await;
		disclose_for(&fixture).await;
		let registry = NativeChatRegistry::default();
		assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
		let view = actor.public_view(&fixture.context, vec![]).await.unwrap();
		let mut request_ids = vec![profile_frames(&view.prepared)[0].request_id.clone()];

		for attempt in 2..=profile::MAX_PROFILE_ATTEMPTS {
			lapse_profile_references(&actor).await;
			actor.reconcile(&fixture.context, &registry).await.unwrap();
			let view = actor.public_view(&fixture.context, vec![]).await.unwrap();
			let frames = profile_frames(&view.prepared);
			assert_eq!(frames.len(), 1, "attempt {attempt} is offered");
			let resent = frames[0];
			assert!(!request_ids.contains(&resent.request_id), "attempt {attempt} is a new frame");
			assert!(
				resent
					.statement
					.expiry
					.is_some_and(|expiry| (expiry >> 32) > current_unix_secs()),
				"attempt {attempt} is signed for a new lifetime"
			);
			request_ids.push(resent.request_id.clone());
		}

		lapse_profile_references(&actor).await;
		actor.reconcile(&fixture.context, &registry).await.unwrap();
		let view = actor.public_view(&fixture.context, vec![]).await.unwrap();
		assert!(
			profile_frames(&view.prepared).is_empty(),
			"the last attempt is dropped, not re-signed"
		);
		assert!(
			!actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"and nothing is queued again while the disclosure is unchanged"
		);

		crate::runtime::profile::write_disclosure(
			fixture.platform.as_ref(),
			profile::profile_owner(&fixture.context),
			&crate::runtime::profile::Disclosure {
				product_id: "seity.dot".into(),
				reference: format!("{PROFILE_REFERENCE}ff"),
				revision: 1,
				all_chat_apps: true,
				app_products: Vec::new(),
				contacts: Vec::new(),
			},
		)
		.await
		.unwrap();
		assert!(
			actor.publish_profile_reference(&fixture.context).await.unwrap(),
			"a new disclosure is sent"
		);
		lapse_profile_references(&actor).await;
		actor.reconcile(&fixture.context, &registry).await.unwrap();
		let view = actor.public_view(&fixture.context, vec![]).await.unwrap();
		assert_eq!(view.prepared.len(), 1, "and has attempts of its own when it lapses");
	});
}

#[test]
fn a_reconcile_sends_a_reference_no_trigger_queued() {
	block_on(async {
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		seed_peer(&actor, &identity, &[&DeviceFixture::new(1)]).await;
		// Stored with no Chat told, as by a host that stopped before relaying.
		disclose_for(&fixture).await;
		actor.reconcile(&fixture.context, &NativeChatRegistry::default()).await.unwrap();
		let view = actor.public_view(&fixture.context, vec![]).await.unwrap();
		let peers: Vec<[u8; 32]> =
			profile_frames(&view.prepared).iter().map(|frame| frame.peer_identity).collect();
		assert_eq!(peers, vec![identity.account]);
	});
}

#[test]
fn a_peer_that_becomes_ready_is_sent_the_disclosure_in_that_request() {
	block_on(async {
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let registry = NativeChatRegistry::default();
		let actor = registry.chat(&fixture.context, PRODUCT).await.unwrap();
		let identity = IdentityFixture::new();
		let peer = DeviceFixture::new(1);
		seed_peer(&actor, &identity, &[&peer]).await;
		// Retiring the legacy device leaves the peer unready until it
		// acknowledges.
		let added = wire::encode_device_added_message(
			"own-device",
			fixture.timestamp,
			&actor.public.account_id,
			&actor.public.chat_public_key,
		)
		.unwrap();
		let removed = wire::encode_device_removed_message(
			"legacy-device",
			fixture.timestamp,
			&actor.legacy_account,
		)
		.unwrap();
		actor
			.prepare(
				&fixture.context,
				identity.account,
				HostNativeChatRoute::Device,
				wire::encode_transport_request_plaintext("retire-legacy", &[added, removed])
					.unwrap(),
			)
			.await
			.unwrap();
		disclose_for(&fixture).await;
		let initialized = registry
			.execute(
				fixture.context.clone(),
				PRODUCT.into(),
				HostProductDeviceChatRequest::Initialize,
			)
			.await
			.unwrap();
		assert!(initialized.prepared.is_empty(), "a peer that is not ready is sent nothing");

		let opened = registry
			.execute(
				fixture.context.clone(),
				PRODUCT.into(),
				HostProductDeviceChatRequest::Open {
					statement: acknowledgment(&actor, &identity, &peer, "retire-legacy", false),
				},
			)
			.await
			.unwrap();
		let peers: Vec<[u8; 32]> = profile_frames(&opened.prepared)
			.iter()
			.map(|frame| frame.peer_identity)
			.collect();
		assert_eq!(
			peers,
			vec![identity.account],
			"the acknowledgement that makes it ready brings the reference"
		);
	});
}

/// A contact is named from the verified roster of the Chat it is a contact
/// of; a peer the roster does not hold, or another product's contact, gets
/// no name when the directory cannot supply one.
#[test]
fn a_contact_is_named_by_the_roster_of_its_own_chat() {
	block_on(async {
		let fixture = Fixture::new();
		let registry = NativeChatRegistry::default();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let chat = registry.chat(&fixture.context, PRODUCT).await.unwrap();
		let identity = IdentityFixture::new();
		seed_peer(&chat, &identity, &[&DeviceFixture::new(1)]).await;

		assert_eq!(
			registry
				.contact_username(&fixture.context, PRODUCT, identity.account)
				.await
				.as_deref(),
			Some("peer.dot"),
			"the name the host verified when the contact was added"
		);
		assert_eq!(
			registry.contact_username(&fixture.context, PRODUCT, [0xee; 32]).await,
			None,
			"a peer not on the roster does not borrow a contact's name"
		);
		assert_eq!(
			registry.contact_username(&fixture.context, "other.dot", identity.account).await,
			None,
			"another product's Chat does not lend its roster"
		);
	});
}

/// Each open Chat of the wallet whose disclosure changed relays it, whichever
/// product it belongs to; another wallet's Chat relays nothing.
#[test]
fn a_changed_disclosure_is_relayed_by_the_open_chats_of_its_wallet() {
	use crate::runtime::profile::{Disclosure, clear_disclosure, write_disclosure};
	let fixture = Fixture::new();
	let mut other_wallet = fixture.context.clone();
	other_wallet.session.public_key = [9; 32];
	let registry = NativeChatRegistry::default();
	let identity = IdentityFixture::new();
	let open = |context: &NativeChatContext, product: &str| {
		block_on(async {
			set_product_grants(
				&fixture.platform,
				product,
				crate::platform::PermissionAuthorizationStatus::Authorized,
			)
			.await;
			let chat = registry.chat(context, product).await.unwrap();
			seed_peer(&chat, &identity, &[&DeviceFixture::new(1)]).await;
			chat
		})
	};
	let chats = [open(&fixture.context, PRODUCT), open(&fixture.context, "other.dot")];
	let bystander = open(&other_wallet, PRODUCT);
	let relayed = |chat: &Arc<NativeChatActor>, withdrawn: bool| {
		block_on(chat.store.read(|state| {
			state.profile_shared.iter().any(|watermark| {
				watermark.peer == identity.account && watermark.digest.is_none() == withdrawn
			}) && state
				.outbox
				.iter()
				.any(|entry| matches!(entry.kind, OutgoingKind::ProfileReference(_)))
		}))
		.unwrap()
	};
	// Both wallets hold a disclosure; only the first changed it.
	for context in [&fixture.context, &other_wallet] {
		block_on(write_disclosure(
			fixture.platform.as_ref(),
			profile::profile_owner(context),
			&Disclosure {
				product_id: "seity.dot".into(),
				reference: PROFILE_REFERENCE.into(),
				revision: 1,
				all_chat_apps: true,
				app_products: Vec::new(),
				contacts: Vec::new(),
			},
		))
		.unwrap();
	}

	registry.relay_profile_disclosure(fixture.context.clone());
	wait_until(
		|| chats.iter().all(|chat| relayed(chat, false)),
		"every open Chat of the wallet relays the disclosure",
	);
	block_on(clear_disclosure(fixture.platform.as_ref(), profile::profile_owner(&fixture.context)))
		.unwrap();
	registry.relay_profile_disclosure(fixture.context.clone());
	wait_until(|| chats.iter().all(|chat| relayed(chat, true)), "and then its withdrawal");
	assert!(
		block_on(bystander.store.read(|state| state.profile_shared.is_empty())).unwrap(),
		"another wallet's Chat is not told"
	);
}

async fn open_personal_profile_frame(
	fixture: &Fixture,
	actor: &Arc<NativeChatActor>,
	identity: &IdentityFixture,
	peer: &DeviceFixture,
	request_id: &str,
	(revision, timestamp): (u64, u64),
	reference: Option<&str>,
) {
	let frame = wire::encode_personal_profile_reference_message(
		&format!("{request_id}-frame"),
		timestamp,
		revision,
		"seity.dot",
		reference,
	)
	.unwrap();
	let plaintext = wire::encode_transport_request_plaintext(request_id, &[frame]).unwrap();
	let packet = native_packet(actor, identity, peer, &plaintext, false, false);
	let (opened, _) = actor
		.open_statement(&fixture.context, &NativeChatRegistry::default(), packet)
		.await
		.unwrap();
	assert!(
		opened
			.iter()
			.all(|opened| !contains(&opened.plaintext, PROFILE_REFERENCE.as_bytes()))
	);
}

async fn queued_profile_contents(
	fixture: &Fixture,
	actor: &Arc<NativeChatActor>,
	identity: &IdentityFixture,
	device: &DeviceFixture,
) -> Vec<wire::V2ChatMessageContent> {
	actor
		.public_view(&fixture.context, Vec::new())
		.await
		.unwrap()
		.prepared
		.into_iter()
		.filter(|entry| entry.peer_identity == identity.account)
		.map(|entry| {
			let wire::V2StatementTransportData::MultiRequest(native) =
				open_output(actor, identity, &entry.statement, false, false)
			else {
				panic!("profile must use authenticated multi-device transport");
			};
			let body = open_body(actor, device, &native.encrypted_request, &native.devices_info);
			let request = wire::decode_message_exchange_request_plaintext(&body).unwrap();
			assert_eq!(request.messages.len(), 1);
			wire::decode_message(&request.messages[0]).unwrap().content
		})
		.collect()
}

#[test]
fn profile_audiences_select_exact_identity_accounts_and_keep_scopes_independent_after_restart() {
	block_on(async {
		use crate::runtime::profile::{Disclosure, read_disclosure_state, write_disclosure};
		let fixture = Fixture::new();
		for product in [PRODUCT, "other.dot"] {
			set_product_grants(
				&fixture.platform,
				product,
				crate::platform::PermissionAuthorizationStatus::Authorized,
			)
			.await;
		}
		let actor = fixture.actor().await;
		let other = NativeChatActor::open(&fixture.context, "other.dot").await.unwrap();
		let selected = IdentityFixture::new();
		let bystander =
			IdentityFixture { account: keypair(0x72).public.to_bytes(), secret: [0x73; 32] };
		let device = DeviceFixture::new(1);
		let other_device = DeviceFixture::new(2);
		for chat in [&actor, &other] {
			seed_peer(chat, &selected, &[&device]).await;
			seed_peer(chat, &bystander, &[&other_device]).await;
		}
		let owner = profile::profile_owner(&fixture.context);
		let mut disclosure = Disclosure {
			product_id: "seity.dot".into(),
			reference: PROFILE_REFERENCE.into(),
			revision: 1,
			all_chat_apps: false,
			app_products: vec![PRODUCT.into()],
			contacts: vec![selected.account, other_device.account()],
		};
		write_disclosure(fixture.platform.as_ref(), owner, &disclosure).await.unwrap();
		assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
		assert!(other.publish_profile_reference(&fixture.context).await.unwrap());
		let personal_share = wire::V2ChatMessageContent::PersonalProfileReference {
			discloser_product_id: "seity.dot".into(),
			reference: Some(PROFILE_REFERENCE.into()),
			revision: 1,
		};
		assert_eq!(
			queued_profile_contents(&fixture, &other, &selected, &device).await,
			vec![personal_share.clone()]
		);
		assert_eq!(
			queued_profile_contents(&fixture, &actor, &selected, &device).await,
			vec![
				wire::V2ChatMessageContent::ProfileReference {
					discloser_product_id: "seity.dot".into(),
					reference: Some(PROFILE_REFERENCE.into()),
				},
				personal_share
			]
		);
		assert_eq!(
			queued_profile_contents(&fixture, &actor, &bystander, &other_device).await,
			vec![wire::V2ChatMessageContent::ProfileReference {
				discloser_product_id: "seity.dot".into(),
				reference: Some(PROFILE_REFERENCE.into()),
			}]
		);
		assert!(
			queued_profile_contents(&fixture, &other, &bystander, &other_device)
				.await
				.is_empty(),
			"a selected device account must not be translated to its peer identity"
		);

		disclosure.contacts.clear();
		write_disclosure(fixture.platform.as_ref(), owner, &disclosure).await.unwrap();
		assert!(
			queued_profile_contents(&fixture, &actor, &selected, &device).await.is_empty(),
			"a response cannot expose superseded pending shares before the relay runs"
		);
		let platform = fixture.platform.clone();
		fixture.tasks.stop();
		drop(actor);
		drop(other);
		drop(fixture);
		let fixture = Fixture::on_platform(platform);
		let actor = fixture.actor().await;
		assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
		let revision = read_disclosure_state(fixture.platform.as_ref(), owner).await.unwrap().0;
		assert_eq!(
			queued_profile_contents(&fixture, &actor, &selected, &device).await,
			vec![
				wire::V2ChatMessageContent::ProfileReference {
					discloser_product_id: "seity.dot".into(),
					reference: Some(PROFILE_REFERENCE.into()),
				},
				wire::V2ChatMessageContent::PersonalProfileReference {
					discloser_product_id: "seity.dot".into(),
					reference: None,
					revision,
				},
			],
			"a never-delivered personal share still requires a durable withdrawal"
		);

		disclosure.app_products.clear();
		disclosure.contacts = vec![selected.account];
		write_disclosure(fixture.platform.as_ref(), owner, &disclosure).await.unwrap();
		assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
		let revision = read_disclosure_state(fixture.platform.as_ref(), owner).await.unwrap().0;
		assert_eq!(
			queued_profile_contents(&fixture, &actor, &selected, &device).await,
			vec![
				wire::V2ChatMessageContent::ProfileReference {
					discloser_product_id: "seity.dot".into(),
					reference: None,
				},
				wire::V2ChatMessageContent::PersonalProfileReference {
					discloser_product_id: "seity.dot".into(),
					reference: Some(PROFILE_REFERENCE.into()),
					revision,
				},
			],
			"a personal share cannot overwrite a pending app withdrawal"
		);
	});
}

#[test]
fn personal_references_render_across_apps_with_independent_withdrawals_and_global_replay_order() {
	block_on(async {
		use crate::runtime::profile::received_reference;
		let (fixture, authority) = active_avatar_fixture().await;
		let actor = fixture.actor().await;
		let other = NativeChatActor::open(&fixture.context, "other.dot").await.unwrap();
		let identity = IdentityFixture::new();
		let device = DeviceFixture::new(1);
		seed_peer(&actor, &identity, &[&device]).await;
		seed_peer(&other, &identity, &[&device]).await;
		let owner = profile::profile_owner(&fixture.context);
		let (runtime, host) = avatar_runtime(&fixture, authority, "not-chat.dot");
		Profile::place_contact_avatars(
			&runtime,
			&truapi::CallContext::default(),
			truapi::versioned::profile::HostProfilePlaceContactAvatarsRequest::V2(
				truapi::v02::HostProfilePlaceContactAvatarsRequest {
					surface_width: 100,
					surface_height: 100,
					own: None,
					slots: vec![truapi::v01::ContactAvatarSlot {
						slot: 1,
						peer_identity: identity.account,
						rect: truapi::v01::AvatarRect { x: 0, y: 0, width: 40, height: 40 },
						clip: truapi::v01::AvatarRect { x: 0, y: 0, width: 100, height: 100 },
					}],
				},
			),
		)
		.await
		.unwrap();
		open_personal_profile_frame(
			&fixture,
			&other,
			&identity,
			&device,
			"personal-share",
			(10, fixture.timestamp),
			Some(PROFILE_REFERENCE),
		)
		.await;
		let draws = host.wait_for(2);
		assert_eq!(draws[1].0, "not-chat.dot");
		assert_eq!(draws[1].1.avatars[0].reference, PROFILE_REFERENCE);
		for product in [PRODUCT, "other.dot", "not-chat.dot"] {
			assert_eq!(
				received_reference(fixture.platform.as_ref(), owner, product, &identity.account)
					.await
					.unwrap()
					.unwrap()
					.reference
					.as_deref(),
				Some(PROFILE_REFERENCE)
			);
		}
		let app_reference = format!("{PROFILE_REFERENCE}ff");
		open_profile_frame(
			&fixture,
			&actor,
			&identity,
			&device,
			"app-share",
			fixture.timestamp + 1,
			Some(&app_reference),
		)
		.await;
		assert_eq!(
			held_reference(&fixture, &identity).await.as_deref(),
			Some(app_reference.as_str())
		);
		open_personal_profile_frame(
			&fixture,
			&actor,
			&identity,
			&device,
			"personal-withdrawal",
			(11, fixture.timestamp + 2),
			None,
		)
		.await;
		assert_eq!(
			held_reference(&fixture, &identity).await.as_deref(),
			Some(app_reference.as_str()),
			"a personal withdrawal cannot remove an app grant"
		);
		assert!(host.wait_for(3)[2].1.avatars.is_empty());
		open_personal_profile_frame(
			&fixture,
			&other,
			&identity,
			&device,
			"late-stale-share",
			(10, fixture.timestamp + 100),
			Some(PROFILE_REFERENCE),
		)
		.await;
		assert!(
			received_reference(fixture.platform.as_ref(), owner, "not-chat.dot", &identity.account)
				.await
				.unwrap()
				.unwrap()
				.reference
				.is_none(),
			"relay time cannot defeat a cross-app tombstone"
		);
		open_personal_profile_frame(
			&fixture,
			&other,
			&identity,
			&device,
			"personal-regrant",
			(12, fixture.timestamp),
			Some(PROFILE_REFERENCE),
		)
		.await;
		let redraws = host.wait_for(4);
		assert!(
			redraws[3].1.avatars[0].shared_at > draws[1].1.avatars[0].shared_at,
			"a newer personal revision refreshes the profile despite another actor's older clock"
		);
		open_profile_frame(
			&fixture,
			&actor,
			&identity,
			&device,
			"app-withdrawal",
			fixture.timestamp + 4,
			None,
		)
		.await;
		assert_eq!(
			held_reference(&fixture, &identity).await.as_deref(),
			Some(PROFILE_REFERENCE),
			"an app withdrawal exposes the independent personal fallback"
		);
		open_personal_profile_frame(
			&fixture,
			&actor,
			&identity,
			&device,
			"late-stale-withdrawal",
			(11, fixture.timestamp + 101),
			None,
		)
		.await;
		assert_eq!(held_reference(&fixture, &identity).await.as_deref(), Some(PROFILE_REFERENCE));
		let platform = fixture.platform.clone();
		let session = fixture.context.session.clone();
		drop(runtime);
		fixture.tasks.stop();
		drop(actor);
		drop(other);
		drop(fixture);
		let mut fixture = Fixture::on_platform(platform);
		fixture.context.session = session;
		let actor = fixture.actor().await;
		open_personal_profile_frame(
			&fixture,
			&actor,
			&identity,
			&device,
			"restart-stale-share",
			(10, fixture.timestamp + 200),
			Some(&app_reference),
		)
		.await;
		assert_eq!(held_reference(&fixture, &identity).await.as_deref(), Some(PROFILE_REFERENCE));
		let other_owner = crate::runtime::profile::ProfileOwner { genesis_hash: [99; 32], ..owner };
		assert!(
			received_reference(fixture.platform.as_ref(), other_owner, PRODUCT, &identity.account)
				.await
				.unwrap()
				.is_none()
		);
	});
}

#[test]
fn profile_storage_migrates_legacy_audiences_and_retains_retraction_sequence() {
	block_on(async {
		use crate::runtime::profile::{
			clear_disclosure, read_disclosure, read_disclosure_state, write_disclosure,
		};
		let fixture = Fixture::new();
		let owner = profile::profile_owner(&fixture.context);
		for (raw, revision) in [
			(("seity.dot".to_string(), PROFILE_REFERENCE.to_string()).encode(), 0),
			(("seity.dot".to_string(), PROFILE_REFERENCE.to_string(), 42u64).encode(), 42),
		] {
			crate::platform::CoreStorage::write_core_storage(
				fixture.platform.as_ref(),
				owner.disclosure_key(),
				raw,
			)
			.await
			.unwrap();
			let legacy = read_disclosure(fixture.platform.as_ref(), owner).await.unwrap().unwrap();
			assert!(legacy.all_chat_apps);
			assert!(legacy.app_products.is_empty() && legacy.contacts.is_empty());
			assert_eq!(legacy.revision, revision);
			clear_disclosure(fixture.platform.as_ref(), owner).await.unwrap();
			assert_eq!(
				read_disclosure_state(fixture.platform.as_ref(), owner).await.unwrap(),
				(revision + 1, None)
			);
			write_disclosure(fixture.platform.as_ref(), owner, &legacy).await.unwrap();
			assert_eq!(
				read_disclosure_state(fixture.platform.as_ref(), owner).await.unwrap().0,
				revision + 2
			);
		}
	});
}

#[test]
fn personal_pending_shares_are_removed_while_unready_and_withdrawn_when_ready() {
	block_on(async {
		use crate::runtime::profile::{
			Disclosure, ProfileScope, clear_disclosure, write_disclosure,
		};
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		let device = DeviceFixture::new(1);
		seed_peer(&actor, &identity, &[&device]).await;
		let owner = profile::profile_owner(&fixture.context);
		write_disclosure(
			fixture.platform.as_ref(),
			owner,
			&Disclosure {
				product_id: "seity.dot".into(),
				reference: PROFILE_REFERENCE.into(),
				revision: 1,
				all_chat_apps: false,
				app_products: Vec::new(),
				contacts: vec![identity.account],
			},
		)
		.await
		.unwrap();
		actor.publish_profile_reference(&fixture.context).await.unwrap();
		let peer = identity.account;
		actor
			.store
			.update(move |state| {
				state.peer_mut(&peer)?.established = false;
				Ok(())
			})
			.await
			.unwrap();
		clear_disclosure(fixture.platform.as_ref(), owner).await.unwrap();
		assert!(!actor.publish_profile_reference(&fixture.context).await.unwrap());
		actor
			.store
			.read(|state| {
				assert!(
					state
						.outbox
						.iter()
						.all(|entry| entry.kind.profile_scope() != Some(ProfileScope::Personal))
				);
				assert_eq!(state.profile_shared[0].scope, ProfileScope::Personal);
				assert!(state.profile_shared[0].digest.is_some());
			})
			.await
			.unwrap();
		actor
			.store
			.update(move |state| {
				state.peer_mut(&peer)?.established = true;
				Ok(())
			})
			.await
			.unwrap();
		actor.publish_profile_reference(&fixture.context).await.unwrap();
		assert_eq!(
			queued_profile_contents(&fixture, &actor, &identity, &device).await,
			vec![wire::V2ChatMessageContent::PersonalProfileReference {
				discloser_product_id: "seity.dot".into(),
				reference: None,
				revision: 2,
			}]
		);
		for _ in 1..profile::MAX_PROFILE_ATTEMPTS {
			lapse_profile_references(&actor).await;
			assert!(actor.publish_profile_reference(&fixture.context).await.unwrap());
		}
		lapse_profile_references(&actor).await;
		assert!(!actor.publish_profile_reference(&fixture.context).await.unwrap());
		assert!(queued_profile_contents(&fixture, &actor, &identity, &device).await.is_empty());
	});
}

// ---- host channel bootstrap (seity doc/HOST_CHANNEL_PLAN.md, steps 3-4) ----

#[test]
fn a_ready_peer_gets_one_host_channel_bootstrap_per_session() {
	block_on(async {
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		let peer = DeviceFixture::new(1);
		seed_peer(&actor, &identity, &[&peer]).await;

		assert!(
			actor.publish_host_channel_bootstraps(&fixture.context).await.unwrap(),
			"a ready peer is bootstrapped"
		);
		assert!(
			!actor.publish_host_channel_bootstraps(&fixture.context).await.unwrap(),
			"and only once per session"
		);
		let packets: Vec<Outgoing> = actor
			.store
			.read(|state| {
				state
					.outbox
					.iter()
					.filter(|entry| entry.kind == OutgoingKind::HostChannelBootstrap)
					.cloned()
					.collect()
			})
			.await
			.unwrap();
		assert_eq!(packets.len(), 1);
		let packet = &packets[0];
		assert!(packet.request_id.starts_with("hostchan-"));
		let wire::V2StatementTransportData::MultiRequest(native) =
			open_output(&actor, &identity, &packet.statement, false, false)
		else {
			panic!("a bootstrap is a native multi-device request")
		};
		let body = open_body(&actor, &peer, &native.encrypted_request, &native.devices_info);
		let decoded = wire::decode_message_exchange_request_plaintext(&body).unwrap();
		assert_eq!(decoded.messages.len(), 1);
		let message = wire::decode_message(&decoded.messages[0]).unwrap();
		let expected = crate::host_logic::host_channel::ChannelKey::derive(
			&fixture.context.entropy,
			&fixture.context.genesis_hash,
			&identity.account,
		)
		.public();
		assert_eq!(
			message.content,
			wire::V2ChatMessageContent::HostChannelBootstrap {
				version: 1,
				channel_public_key: expected,
			}
		);
		// The relay sends it alongside the profile frames.
		let fixture2 = Fixture::new();
		set_product_grants(
			&fixture2.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor2 = fixture2.actor().await;
		seed_peer(&actor2, &identity, &[&peer]).await;
		actor2.relay_profile_reference(&fixture2.context).await;
		assert!(
			actor2
				.store
				.read(|state| state
					.outbox
					.iter()
					.any(|entry| entry.kind == OutgoingKind::HostChannelBootstrap))
				.await
				.unwrap()
		);
	});
}

/// The Chat product submits what the response's `prepared` list hands it,
/// so a bootstrap the outbox holds but that list omits never reaches the
/// peer.
#[test]
fn a_queued_host_channel_bootstrap_is_handed_to_the_product() {
	block_on(async {
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		)
		.await;
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		let peer = DeviceFixture::new(1);
		seed_peer(&actor, &identity, &[&peer]).await;
		assert!(actor.publish_host_channel_bootstraps(&fixture.context).await.unwrap());
		let packet = outgoing(&actor, OutgoingKind::HostChannelBootstrap).await;

		let view = actor.public_view(&fixture.context, vec![]).await.unwrap();
		let handed: Vec<String> =
			view.prepared.iter().map(|prepared| prepared.request_id.clone()).collect();
		assert_eq!(handed, vec![packet.request_id]);
	});
}

/// Seed `other` as a ready contact of `actor`, with the keys `other` really has.
async fn seed_actor_peer(actor: &NativeChatActor, other: &NativeChatActor) {
	let peer = Peer {
		identity: other.public.identity_account_id,
		root_key: other.public.identity_chat_public_key,
		username: None,
		devices: vec![DeviceRecord {
			account: other.public.account_id,
			key: Some(other.public.chat_public_key),
			active: true,
			timestamp: 0,
			message_id: "authenticated-fixture".into(),
		}],
		invitation: None,
		invitation_timestamp: None,
		invitation_text: None,
		established: true,
		revocation_request: None,
		revocation_acked: true,
		revocation_acks: vec![other.public.account_id],
		revision: 1,
	};
	actor
		.store
		.update(move |state| {
			state.peers.push(peer);
			Ok(())
		})
		.await
		.unwrap();
}

/// Two hosts that are each other's ready contacts send their host-channel keys
/// through Chat and open each other's: both then derive the same pair, so the
/// topic one posts on is the topic the other watches.
#[test]
fn two_hosts_exchange_host_channel_keys_over_chat_and_meet_on_one_topic() {
	block_on(async {
		let alice = Fixture::new();
		let mut bob = Fixture::new();
		bob.context.entropy = Arc::new(RootEntropy::new([0x55; 16]));
		bob.context.session.public_key = [9; 32];
		for fixture in [&alice, &bob] {
			set_product_grants(
				&fixture.platform,
				PRODUCT,
				crate::platform::PermissionAuthorizationStatus::Authorized,
			)
			.await;
		}
		let alice_actor = alice.actor().await;
		let bob_actor = bob.actor().await;
		seed_actor_peer(&alice_actor, &bob_actor).await;
		seed_actor_peer(&bob_actor, &alice_actor).await;

		for (sender_fixture, sender, receiver_fixture, receiver) in
			[(&alice, &alice_actor, &bob, &bob_actor), (&bob, &bob_actor, &alice, &alice_actor)]
		{
			assert!(sender.publish_host_channel_bootstraps(&sender_fixture.context).await.unwrap());
			let packet = outgoing(sender, OutgoingKind::HostChannelBootstrap).await;
			receiver
				.open_statement(
					&receiver_fixture.context,
					&NativeChatRegistry::default(),
					packet.statement,
				)
				.await
				.unwrap();
		}

		let held = |fixture: &Fixture, peer: [u8; 32]| {
			let platform = fixture.platform.clone();
			let owner = profile::profile_owner(&fixture.context);
			async move {
				crate::runtime::host_channel::read_peers(platform.as_ref(), owner)
					.await
					.unwrap()
					.into_iter()
					.find(|held| held.peer_identity == peer)
					.map(|held| held.channel_public_key)
					.expect("the contact's channel key is stored")
			}
		};
		let pair = |fixture: &Fixture, peer: [u8; 32], key: [u8; 32]| {
			crate::host_logic::host_channel::ChannelKey::derive(
				&fixture.context.entropy,
				&fixture.context.genesis_hash,
				&peer,
			)
			.pair(&key)
			.unwrap()
		};
		let bob_identity = bob_actor.public.identity_account_id;
		let alice_identity = alice_actor.public.identity_account_id;
		let alice_pair = pair(&alice, bob_identity, held(&alice, bob_identity).await);
		let bob_pair = pair(&bob, alice_identity, held(&bob, alice_identity).await);
		assert_eq!(alice_pair.topic(), bob_pair.topic());
	});
}

async fn open_bootstrap_frame(
	fixture: &Fixture,
	actor: &Arc<NativeChatActor>,
	identity: &IdentityFixture,
	peer: &DeviceFixture,
	request_id: &str,
	timestamp: u64,
	key: &[u8; 32],
) {
	let frame =
		wire::encode_host_channel_bootstrap_message(&format!("{request_id}-frame"), timestamp, key)
			.unwrap();
	let plaintext = wire::encode_transport_request_plaintext(request_id, &[frame]).unwrap();
	let packet = native_packet(actor, identity, peer, &plaintext, false, false);
	actor
		.open_statement(&fixture.context, &NativeChatRegistry::default(), packet)
		.await
		.unwrap();
}

async fn held_channel_key(fixture: &Fixture, identity: &IdentityFixture) -> Option<[u8; 32]> {
	crate::runtime::host_channel::read_peers(
		fixture.platform.as_ref(),
		profile::profile_owner(&fixture.context),
	)
	.await
	.unwrap()
	.into_iter()
	.find(|held| held.peer_identity == identity.account)
	.map(|held| held.channel_public_key)
}

#[test]
fn a_received_bootstrap_stores_the_peers_key_and_a_later_one_replaces_it() {
	block_on(async {
		let fixture = Fixture::new();
		let actor = fixture.actor().await;
		let identity = IdentityFixture::new();
		let peer = DeviceFixture::new(1);
		seed_peer(&actor, &identity, &[&peer]).await;
		assert_eq!(held_channel_key(&fixture, &identity).await, None);

		let first = wire::x25519_public_key(&[0x51; 32]);
		open_bootstrap_frame(
			&fixture,
			&actor,
			&identity,
			&peer,
			"boot-1",
			fixture.timestamp,
			&first,
		)
		.await;
		assert_eq!(held_channel_key(&fixture, &identity).await, Some(first));

		let second = wire::x25519_public_key(&[0x52; 32]);
		open_bootstrap_frame(
			&fixture,
			&actor,
			&identity,
			&peer,
			"boot-2",
			fixture.timestamp + 1,
			&second,
		)
		.await;
		assert_eq!(held_channel_key(&fixture, &identity).await, Some(second));
	});
}

#[test]
fn a_ready_peers_bootstrap_survives_legacy_migration() {
	block_on(async {
		let fixture = Fixture::new();
		set_product_grants(
			&fixture.platform,
			PRODUCT,
			crate::platform::PermissionAuthorizationStatus::Authorized,
		).await;
		let registry = NativeChatRegistry::default();
		let actor = registry.chat(&fixture.context, PRODUCT).await.unwrap();
		let identity = IdentityFixture::new();
		seed_peer(&actor, &identity, &[&DeviceFixture::new(1)]).await;
		actor.store.update(|state| {
			state.boundary.legacy_pending = true;
			Ok(())
		}).await.unwrap();
		let initialized = registry.execute(
			fixture.context.clone(), PRODUCT.into(), HostProductDeviceChatRequest::Initialize,
		).await.unwrap();
		assert!(!initialized.prepared.iter().any(|frame| frame.request_id.starts_with("hostchan-")));
		let migration_id = initialized.migration_id.expect("legacy Chat offered migration");
		let migrated = registry.execute(
			fixture.context.clone(), PRODUCT.into(),
			HostProductDeviceChatRequest::CommitMigration { migration_id },
		).await.unwrap();
		let bootstrap = migrated.prepared.iter()
			.find(|frame| frame.request_id.starts_with("hostchan-"))
			.expect("commit offers the bootstrap to Chat rather than retiring it");
		assert_eq!(bootstrap.peer_identity, identity.account);
	});
}
