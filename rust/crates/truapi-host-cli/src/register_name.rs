//! Full-person username registration through `DotnsGateway.register_name`.
//!
//! Builds and submits the v5 general transaction on Asset Hub. The signer's
//! RFC-0028 `peopl.<suffix>` account 0 is the call's `who`. The full-person
//! bandersnatch key proves People-ring membership bound to the dotNS gateway
//! context. A fresh
//! sr25519 signature over the inherited-implication digest travels in the
//! `AsDotnsGateway` extension.
//!
//! Requires a recognized full person. The account's full-person key must be
//! `Included` in a People ring already propagated to Asset Hub.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use subxt::{tx::Signer, utils::H256};
use tracing::debug;
use truapi::{
	Sr25519Signer,
	chain::EvmContractCaller,
	host_logic::{
		dotns_gateway::{
			AsDotnsGatewayExtension, ClaimBlocker, Link, MAX_BASE_LABEL_LEN, MIN_PERSON_LABEL_LEN,
			RegisterNameCallArgs, account_to_h160, build_register_proof_message,
			expire_reservation_call, is_dotted_lite_username, is_registrable_full_label,
			register_proof_context,
		},
		root_entropy::RootEntropy,
	},
	statement_allowance::{
		self as alloc, CollectionCandidate, ExtrinsicTarget, FixedPersonhoodSigner,
		PersonhoodSigner, collection::PersonhoodCollection, extension::Metadata, ring,
		rpc::RpcClient,
	},
};

use crate::{
	accounts::IdentityDerivationError, chain::CliChainProvider, dotns_read::AssetHubReader,
	network::Stack,
};

/// Inputs for one full-person registration run.
pub struct RegisterNameConfig {
	/// Network preset providing the People and Asset Hub endpoints.
	pub network: Stack,
	/// BIP-39 entropy of the signing host's root account.
	pub entropy: RootEntropy,
	/// Base label to register: lowercase ASCII letters only (`is_person_label`
	/// in the gateway pallet), at most 32 bytes.
	pub label: String,
	/// Dotted lite username to link (`name.NN`). Without this and without
	/// `chat_key`, the account's own lite username is looked up and linked.
	pub link_lite: Option<String>,
	/// 65-byte ECDH chat key for a standalone (unlinked) registration.
	pub chat_key: Option<[u8; 65]>,
}

/// Registers (or claims) `label` as a full-person username. Waits until the
/// gateway records the account's alias on Asset Hub.
pub async fn register_name(config: &RegisterNameConfig) -> Result<()> {
	// The pallet and the contract reject malformed labels only at submission
	// (as an invalid transaction or a revert), so check the cheap rules here.
	let label = &config.label;
	if !is_registrable_full_label(label) {
		bail!(
			"label {label:?} is not a registrable full-person base label: lowercase ASCII \
             letters only, {MIN_PERSON_LABEL_LEN} to {MAX_BASE_LABEL_LEN} bytes"
		);
	}
	if let Some(lite) = &config.link_lite &&
		!is_dotted_lite_username(lite)
	{
		bail!("--link-lite {lite:?} is not a dotted lite username (`name.NN`)");
	}
	let who = config
		.entropy
		.derive_identity_keypair(config.network.tld())
		.map_err(IdentityDerivationError::from)?;
	let who_public = who.public.to_bytes();

	let mut reader = AssetHubReader::connect(&config.network).await?;
	// Registered and granted names fail only at submission otherwise.
	if !reader.label_available(label).await? {
		bail!(
			"label {label:?} is already registered on dotNS or held by a governance grant, so the \
             gateway cannot issue it"
		);
	}
	// A claim the reservation queue refuses reverts in the gateway call, and the
	// alias wait below would only time out, so a name another account holds
	// fails here, before the proof is built.
	dead_reservations_to_clear(&mut reader, label, &who_public).await?;
	// The gateway rejects a second registration for the account and a lite
	// link the account does not own; both are storage reads, so ask first.
	if reader.account_alias(&who_public).await?.is_some() {
		bail!("this account has already registered a full-person username on the gateway");
	}
	let link = resolve_link(config, &mut reader, &who_public).await?;
	if let Link::LiteUsername(lite) = &link {
		let lite = str::from_utf8(lite).unwrap_or_default();
		match reader.lite_label_owner(lite).await? {
			Some(owner) if owner == who_public => {},
			Some(_) => {
				bail!(
					"lite username {lite:?} was reserved for another account; pass --chat-key for a \
                 standalone registration"
				)
			},
			None => {
				bail!(
					"lite username {lite:?} was not reserved through the dotNS gateway on this \
                 network; pass --chat-key for a standalone registration"
				)
			},
		}
	}

	// Reading the full-person member key's ring and its members from the People
	// chain, pinned to one finalized block.
	let chains = CliChainProvider::new(&config.network);
	let people_location = chains.location(config.network.genesis().people);
	let people_rpc = RpcClient::new(
		chains
			.rpc_client(config.network.genesis().people)
			.await
			.with_context(|| format!("connect to People ({people_location})"))?,
	);
	let people_metadata = alloc::fetch_metadata(&people_rpc).await?;
	let at = people_rpc.finalized_head().await?;
	let full_entropy = config.entropy.derive_full_person_ring_vrf_entropy(config.network.tld());
	let candidates =
		[CollectionCandidate { collection: PersonhoodCollection::People, entropy: full_entropy }];
	let signer = FixedPersonhoodSigner::new(&candidates).await?;
	// The only candidate above is the full-person key.
	const KEY_INDEX: usize = 0;
	let member = signer.member(PersonhoodCollection::People, KEY_INDEX)?;
	let ring_index = ring::read_member_ring_index_at(
		&people_rpc,
		&people_metadata,
		PersonhoodCollection::People,
		&member,
		&at,
	)
	.await
	.context("resolve full-person ring membership (is the account a recognized person?)")?;
	let members =
		ring::read_ring_members_at(&people_rpc, PersonhoodCollection::People, ring_index, &at)
			.await?;
	// `Members.Members` reports a ring index as soon as the key is onboarded;
	// the members read above is sliced to the keys already built into the
	// ring's root, so a fresh member can be missing from it for a few blocks.
	if !members.contains(&member) {
		bail!(
			"the account's full-person key is onboarded into People ring {ring_index} but \
             not yet built into its root; retry once the next root revision is built"
		);
	}
	// The revision of the root the proof is built against, at the same pinned
	// block as the members read, so the two cannot disagree.
	let revision = ring::read_ring_revision(
		&people_rpc,
		&people_metadata,
		PersonhoodCollection::People,
		ring_index,
		&at,
	)
	.await?;
	debug!(ring_index, revision, members = members.len(), "full-person ring resolved");

	// Reading Asset Hub metadata and the exponent the subscriber verifies
	// proofs against.
	let asset_hub_location = chains.location(config.network.genesis().asset_hub);
	let ah_rpc = RpcClient::new(
		chains
			.rpc_client(config.network.genesis().asset_hub)
			.await
			.with_context(|| format!("connect to Asset Hub ({asset_hub_location})"))?,
	);
	let ah_metadata = alloc::fetch_metadata(&ah_rpc).await?;
	let exponent =
		ring::read_subscriber_ring_exponent(&ah_rpc, &ah_metadata, PersonhoodCollection::People)
			.await?;

	// Building the ring-VRF membership proof. It is bound to the gateway context
	// and the registration intent, not to the extrinsic, so it is built once.
	let proof_message = build_register_proof_message(&who_public, config.label.as_bytes(), &link);
	let ring_params = ring::RingParams {
		collection: PersonhoodCollection::People,
		key_index: KEY_INDEX,
		members,
		exponent,
		ring_index,
		block_hash: at,
	};
	let network_suffix = alloc::slot::read_network_suffix(&ah_rpc).await?;
	let context = register_proof_context(&network_suffix)
		.context("Asset Hub's network suffix is not a dotNS TLD")?;
	let ring_proof = signer.prove(&ring_params, &context, &proof_message)?;

	// Asset Hub only verifies proofs against root revisions it has imported
	// from People; wait for this one before building, so the extrinsic is born
	// after the wait.
	alloc::pgas::await_ring_revision(
		&ah_rpc,
		&ah_metadata,
		PersonhoodCollection::People,
		ring_index,
		revision,
	)
	.await
	.context("wait for Asset Hub to import the People ring root revision")?;

	let extrinsics = crate::extrinsic_service(&config.network);
	let asset_hub = ExtrinsicTarget {
		extrinsics: &extrinsics,
		genesis: H256(config.network.genesis().asset_hub),
	};
	let who_signer = Sr25519Signer::from_keypair(&who);
	// Reservations in front of the claim can expire during the proof and the
	// revision wait, so the queue is read again right before the claim. Too many
	// expired or emptied ones are cleared first.
	if let Some(dead) = dead_reservations_to_clear(&mut reader, label, &who_public).await? {
		println!("REGISTER_QUEUE_BLOCKED label={label} dead={dead}");
		clear_reservation_queue(QueueClear {
			reader: &mut reader,
			label,
			who: &who_signer,
			contracts: &crate::asset_hub_contracts(&config.network),
			asset_hub_rpc: &ah_rpc,
			asset_hub_metadata: &ah_metadata,
			network_suffix: &network_suffix,
			asset_hub,
			people_rpc: &people_rpc,
			people_metadata: &people_metadata,
			signer: &signer,
			ring: &ring_params,
		})
		.await?;
	}

	// The account signs the implication with sr25519; the signature travels
	// next to the ring proof in the AsDotnsGateway value.
	let authorizer = AsDotnsGatewayExtension { ring_proof, ring_index, revision, who: &who_signer };
	let call =
		RegisterNameCallArgs { who: who_public, label: config.label.as_bytes().to_vec(), link };
	let extrinsic = extrinsics
		.build_mortal_extrinsic(H256(config.network.genesis().asset_hub))
		.with_call_args("DotnsGateway", "register_name", call)
		.with_origin(&authorizer)
		.build()
		.await?;

	let block = ah_rpc.submit_and_watch(extrinsic.extrinsic.bytes()).await?;
	println!("REGISTER_SUBMITTED label={} block={block}", config.label);

	wait_for_alias(&reader, &who_public).await?;
	let identity = reader.dotns_identity(&who_public).await?;
	println!(
		"REGISTER_CONFIRMED label={} full_username={}",
		config.label,
		identity
			.as_ref()
			.and_then(|identity| identity.full_username())
			.unwrap_or("<pending>")
	);
	Ok(())
}

/// What clearing a name's reservation queue before the claim needs.
struct QueueClear<'a> {
	reader: &'a mut AssetHubReader,
	label: &'a str,
	/// The claiming account, which signs the clearing call and pays its fee.
	who: &'a Sr25519Signer,
	/// Simulates and sends the clearing call on Asset Hub.
	contracts: &'a EvmContractCaller,
	asset_hub_rpc: &'a RpcClient,
	asset_hub_metadata: &'a Metadata,
	/// Asset Hub's suffix for product-scoped proof contexts.
	network_suffix: &'a [u8],
	asset_hub: ExtrinsicTarget<'a>,
	people_rpc: &'a RpcClient,
	people_metadata: &'a Metadata,
	signer: &'a dyn PersonhoodSigner,
	/// The account's People ring, which a PGAS claim proves membership of.
	ring: &'a ring::RingParams,
}

/// Clears the expired and emptied reservations in front of the claim with a
/// `DotnsPopController.expireReservation(label)` signed by the claiming account.
///
/// A gateway claim clears at most `MAX_QUEUE_STEPS_PER_CALL` of them and a
/// reverted claim keeps none of that, so a longer run has to be cleared first.
/// The fee and the storage deposit are paid in PGAS. The account claims PGAS
/// first when it holds less than one claim's worth, or when the dry-run fails
/// because the account cannot fund the storage deposit.
async fn clear_reservation_queue(clear: QueueClear<'_>) -> Result<()> {
	let QueueClear {
		reader,
		label,
		who,
		contracts,
		asset_hub_rpc,
		asset_hub_metadata,
		network_suffix,
		asset_hub,
		people_rpc,
		people_metadata,
		signer,
		ring,
	} = clear;
	let who_public = who.account_id().0;
	let controller = reader.pop_controller();
	let input = expire_reservation_call(label);
	let call_name = format!("DotnsPopController.expireReservation({label:?})");

	let unfunded_deposit =
		asset_hub_metadata.error_indices("Revive", "StorageDepositNotEnoughFunds")?;
	let dry_run = contracts.dry_run(who, &controller, &input).await;
	// A balance below one claim may not cover the fee, and a failed call would
	// leave the next run in the same place, so only a full claim's worth skips it.
	let needs_pgas = match &dry_run {
		Ok(_) => {
			!alloc::pgas::holds_a_full_claim(asset_hub_rpc, asset_hub_metadata, &who_public).await?
		},
		Err(error) if error.is_module_error(unfunded_deposit) => true,
		Err(error) => bail!("{call_name} fails in a dry-run: {error}"),
	};
	let prepared = if needs_pgas {
		let claimed = alloc::pgas::claim_pgas(alloc::pgas::PgasClaim {
			asset_hub_rpc,
			asset_hub_metadata,
			asset_hub_target: asset_hub,
			people_rpc,
			people_metadata,
			signer,
			network_suffix,
			target: &who_public,
			ring,
		})
		.await
		.context("claim PGAS for the reservation queue clearing")?;
		println!("REGISTER_PGAS_CLAIMED block={}", claimed.block_hash);
		// The claim took blocks, so the limits come from a dry-run of the funded account.
		contracts
			.dry_run(who, &controller, &input)
			.await
			.with_context(|| format!("{call_name} fails in a dry-run"))?
	} else {
		dry_run.with_context(|| format!("{call_name} fails in a dry-run"))?
	};
	prepared
		.execute_until_finalized()
		.await
		.with_context(|| format!("send {call_name}"))?;

	// The call can succeed and still leave a run longer than a claim clears, if
	// new reservations expired meanwhile, so read the queue again.
	match reader.claim_blocker(label, &account_to_h160(&who_public)).await? {
		None => {
			println!("REGISTER_QUEUE_CLEARED label={label}");
			Ok(())
		},
		Some(ClaimBlocker::HeldBy(holder)) => Err(held_by_other(label, &holder)),
		Some(ClaimBlocker::ClearFirst { dead }) => bail!(
			"{call_name} went through but {dead} expired or emptied reservations are still in \
			 front of this claim"
		),
	}
}

/// The expired or emptied reservations to clear before `who` can claim `label`,
/// or `None` when the claim clears them itself. Fails when another account's
/// reservation holds the name.
async fn dead_reservations_to_clear(
	reader: &mut AssetHubReader,
	label: &str,
	who: &[u8; 32],
) -> Result<Option<u64>> {
	match reader.claim_blocker(label, &account_to_h160(who)).await? {
		None => Ok(None),
		Some(ClaimBlocker::HeldBy(holder)) => Err(held_by_other(label, &holder)),
		Some(ClaimBlocker::ClearFirst { dead }) => Ok(Some(dead)),
	}
}

/// The refusal for a name whose first active reservation is another account's.
fn held_by_other(label: &str, holder: &[u8; 20]) -> anyhow::Error {
	anyhow::anyhow!(
		"label {label:?} is reserved for 0x{} in its reservation queue; only that account can \
		 claim it",
		hex::encode(holder)
	)
}

/// Resolves the `Link` argument. An explicit chat key wins, then an explicit
/// lite label, then the account's own on-chain lite username.
async fn resolve_link(
	config: &RegisterNameConfig,
	reader: &mut AssetHubReader,
	who: &[u8; 32],
) -> Result<Link> {
	if let Some(chat_key) = config.chat_key {
		return Ok(Link::None(chat_key));
	}
	if let Some(lite) = &config.link_lite {
		return Ok(Link::LiteUsername(lite.as_bytes().to_vec()));
	}
	let identity = reader.dotns_identity(who).await?;
	match identity.and_then(|identity| identity.into_lite_username()) {
		// The resolved name goes into the signed ring-VRF message, so it has
		// to pass the same shape check as an explicit --link-lite: a store can
		// hold a two-digit-suffixed label whose dotted form exceeds the
		// gateway's BaseLabel bound.
		Some(lite) if is_dotted_lite_username(&lite) => {
			debug!(%lite, "linking the account's own lite username");
			Ok(Link::LiteUsername(lite.into_bytes()))
		},
		Some(lite) => {
			bail!(
				"the account's lite username {lite:?} is not a linkable `name.NN` label; pass \
             --chat-key <hex 65 bytes> for a standalone registration"
			)
		},
		None => {
			bail!(
				"account has no lite username to link; pass --link-lite <name.NN> or \
             --chat-key <hex 65 bytes> for a standalone registration"
			)
		},
	}
}

/// Polls `DotnsGateway.AccountAlias[who]` until the registration lands.
async fn wait_for_alias(reader: &AssetHubReader, who: &[u8; 32]) -> Result<()> {
	const MAX_ATTEMPTS: usize = 10;
	for attempt in 1..=MAX_ATTEMPTS {
		if let Some(alias) = reader.account_alias(who).await? {
			println!("REGISTER_ALIAS alias=0x{}", hex::encode(alias));
			return Ok(());
		}
		debug!("DotnsGateway.AccountAlias poll {attempt}/{MAX_ATTEMPTS}: empty");
		if attempt < MAX_ATTEMPTS {
			tokio::time::sleep(Duration::from_secs(4)).await;
		}
	}
	bail!("DotnsGateway.AccountAlias did not appear after registration")
}
