//! Cheques: item secrets sealed to a recipient's X25519 key, with the items
//! in the clear so the recipient can see what it receives.

use std::collections::{BTreeMap, BTreeSet};

use parity_scale_codec::{Decode, Encode};
use sp_crypto_hashing::blake2_256;
use truapi::latest::{
	NftPurseCheque, NftPurseChequeDestination, NftPurseChequeId, NftPurseChequeRecipient,
	NftPurseChequeRecord, NftPurseId, NftPurseItemKey, X25519PublicKey,
};
use zeroize::Zeroizing;

use super::{
	NftPurses, dao,
	operation::{cheque_idempotency_key, operation_key},
};
use crate::{
	durable::RegistrationError,
	host_logic::x25519_seal::{SealError, SealedBox, X25519PrivateKey},
	nft::{
		HandedOffSecret, HandoffError, HandoffRequest, HandoffTag, ImportedItemKey, ItemKey,
		ItemSecret, NftLedger, OperationKey, PurseId, ReclaimRequest, RevokeDetectionHint,
		StartOperationError,
	},
	platform::ProductId,
	store::DbError,
};

/// Version of the cheque format this host writes.
const CHEQUE_VERSION: u8 = 1;

/// Domain of the hash that derives an ephemeral cheque's id from its receive key.
const CHEQUE_ID_DOMAIN: &[u8] = b"nft-purse/cheque-id";

/// Separates the creating product from the cheque id in a handoff tag.
const HANDOFF_TAG_SEPARATOR: &[u8] = b".";

/// Domain of the hash that derives the idempotency key of a cheque's revoke.
const REVOKE_KEY_DOMAIN: &[u8] = b"nft-purse/revoke";

/// The id a cheque for `destination` carries: derived from the receive key,
/// or the static destination's own.
pub fn cheque_id_for(destination: &NftPurseChequeDestination) -> NftPurseChequeId {
	match destination {
		NftPurseChequeDestination::Ephemeral(key) => {
			let preimage = [CHEQUE_ID_DOMAIN, &key.0].concat();
			NftPurseChequeId(blake2_256(&preimage))
		},
		NftPurseChequeDestination::Static { cheque_id, .. } => *cheque_id,
	}
}

/// A cheque nothing refused when it was prepared: its id was unused by its
/// creator and its items idle. Creating it checks both again.
pub struct PreparedCheque {
	ledger: NftLedger,
	creator: ProductId,
	to: NftPurseChequeDestination,
	id: NftPurseChequeId,
	request: HandoffRequest,
}

impl PreparedCheque {
	/// Hands the items off in the cheque and keeps the cheque, with
	/// `created_at` in Unix milliseconds, for [`NftPurses::list_cheques`]. The
	/// items are spent from then on.
	pub async fn create(self, created_at: u64) -> Result<NftPurseCheque, HandoffError<SealError>> {
		let Self { ledger, creator, to, id, request } = self;
		let items = request.keys.clone();
		let from = NftPurseId(request.from.0);
		let destination = to.clone();
		ledger
			.hand_off(
				request,
				|secrets| seal_cheque(&to, id, &items, secrets),
				move |tx, cheque| {
					let record = NftPurseChequeRecord {
						cheque: cheque.clone(),
						from,
						destination,
						created_at,
					};
					dao::insert_cheque(tx, &creator, &record)
				},
			)
			.await
	}
}

impl NftPurses {
	/// Prepares handing `items` of `from` off in a cheque for `to`, made by
	/// `creator`, unless it is refused already. The served handler has
	/// already answered `NoItems` and `PurseNotFound`. A second cheque with
	/// the same id from the same creator is refused as `TagInUse`.
	pub async fn prepare_cheque(
		&self,
		creator: &ProductId,
		from: PurseId,
		to: &NftPurseChequeDestination,
		items: BTreeSet<ItemKey>,
	) -> Result<PreparedCheque, HandoffError<SealError>> {
		let id = cheque_id_for(to);
		let request = HandoffRequest { from, keys: items, tag: handoff_tag(creator, &id) };
		self.ledger.validate_can_handoff(&request).await?;
		let ledger = self.ledger.clone();
		Ok(PreparedCheque { ledger, creator: creator.clone(), to: to.clone(), id, request })
	}

	/// Every cheque `creator` made on this host, oldest first, each as
	/// [`PreparedCheque::create`] returned it. Fails only when the database
	/// fails or holds a cheque that does not decode.
	pub async fn list_cheques(
		&self,
		creator: &ProductId,
	) -> Result<Vec<NftPurseChequeRecord>, DbError> {
		let creator = creator.clone();
		self.db.read(move |conn| dao::cheques_of(conn, &creator)).await
	}

	/// Starts moving what sits at the keys of `creator`'s cheque `id` back
	/// into fresh keys of the purse they left. Each call moves only the keys
	/// with no move yet or whose latest move failed, and moves nothing when
	/// every key is moving or moved. Refuses a cheque `creator` did not make
	/// with `TagNotFound`.
	pub async fn revoke_cheque(
		&self,
		creator: &ProductId,
		id: &NftPurseChequeId,
	) -> Result<(), RegistrationError<StartOperationError>> {
		let operation = revoke_operation(creator, id);
		let tag = handoff_tag(creator, id);
		self.ledger.start_reclaims(ReclaimRequest { operation, tag }).await
	}
}

/// The operation `creator`'s revoke of cheque `id` is registered as.
fn revoke_operation(creator: &ProductId, id: &NftPurseChequeId) -> OperationKey {
	operation_key(creator, cheque_idempotency_key(REVOKE_KEY_DOMAIN, id))
}

/// The tag that names the handoff of the cheque `id` by `creator`, so cheque
/// ids are unique per creating product. The id has a fixed length, so a
/// creator that contains the separator cannot make two tags collide.
fn handoff_tag(creator: &ProductId, id: &NftPurseChequeId) -> HandoffTag {
	HandoffTag([creator.as_str().as_bytes(), HANDOFF_TAG_SEPARATOR, &id.0].concat())
}

/// One item's entry in the plaintext a cheque seals.
#[derive(Encode, Decode, zeroize::ZeroizeOnDrop)]
struct SealedChequeItem {
	/// The secret of the item's key.
	secret: [u8; 64],
	/// Where the item's NFT stood at its key when the cheque was made.
	#[zeroize(skip)]
	revoke_hint: Option<RevokeDetectionHint>,
}

impl From<&HandedOffSecret> for SealedChequeItem {
	fn from(handed_off: &HandedOffSecret) -> Self {
		let secret = *handed_off.secret.as_bytes();
		Self { secret, revoke_hint: handed_off.revoke_hint.clone() }
	}
}

/// The cheque for `to` carrying `items`, whose `secrets` are in the same order.
fn seal_cheque(
	to: &NftPurseChequeDestination,
	id: NftPurseChequeId,
	items: &BTreeSet<ItemKey>,
	secrets: &[HandedOffSecret],
) -> Result<NftPurseCheque, SealError> {
	let entries: Vec<SealedChequeItem> = secrets.iter().map(SealedChequeItem::from).collect();
	let plaintext = Zeroizing::new(entries.encode());
	let sealed = SealedBox::seal(recipient_key(to), &plaintext)?;
	Ok(NftPurseCheque {
		version: CHEQUE_VERSION,
		id,
		recipient: cheque_recipient(to),
		items: items.iter().map(|key| NftPurseItemKey(key.0)).collect(),
		encrypted_secrets: sealed.to_bytes(),
	})
}

/// The X25519 key a cheque for `to` is sealed to.
fn recipient_key(to: &NftPurseChequeDestination) -> X25519PublicKey {
	match to {
		NftPurseChequeDestination::Ephemeral(key) => X25519PublicKey(key.0),
		NftPurseChequeDestination::Static { encryption_key, .. } => *encryption_key,
	}
}

/// What the recipient of a cheque for `to` needs to find its decryption key.
fn cheque_recipient(to: &NftPurseChequeDestination) -> NftPurseChequeRecipient {
	match to {
		NftPurseChequeDestination::Ephemeral(key) => NftPurseChequeRecipient::Ephemeral(*key),
		NftPurseChequeDestination::Static { .. } => NftPurseChequeRecipient::Static,
	}
}

/// Why a cheque did not open into one valid secret per listed item.
#[derive(Debug, thiserror::Error)]
pub enum CorruptedCheque {
	/// The cheque is in a format this host does not read.
	#[error("cheque version {0}, expected {CHEQUE_VERSION}")]
	UnknownVersion(u8),
	/// An item is listed twice.
	#[error("item {} is listed twice", hex::encode(.0.0))]
	DuplicateItem(NftPurseItemKey),
	/// The secrets do not decrypt with the recipient's key.
	#[error(transparent)]
	Seal(#[from] SealError),
	/// The decrypted secrets are not a list of 64-byte secrets.
	#[error("the cheque secrets do not decode: {0}")]
	Encoding(#[from] parity_scale_codec::Error),
	/// The cheque holds a different number of secrets than it lists items.
	#[error("the cheque holds {secrets} secrets for {items} items")]
	SecretCount {
		/// Secrets in the encrypted part.
		secrets: usize,
		/// Items listed.
		items: usize,
	},
	/// A secret is not an sr25519 secret key.
	#[error("the secret at position {position} is not a secret key")]
	InvalidSecret {
		/// Its position among the cheque's secrets.
		position: usize,
	},
	/// A secret signs for a key other than the item listed at its position.
	#[error("the secret listed for item {} signs for {}", hex::encode(.listed.0), hex::encode(.signs_for.0))]
	KeyMismatch {
		/// The item listed at the secret's position.
		listed: NftPurseItemKey,
		/// The key the secret signs for.
		signs_for: ItemKey,
	},
}

/// The items of a cheque, opened.
pub struct OpenedCheque {
	/// Each listed item with its secret, in the listed order.
	pub keys: Vec<ImportedItemKey>,
	/// What the sender said about where each key's NFT stood at the key, for
	/// the keys it said it about.
	pub revoke_hints: BTreeMap<ItemKey, RevokeDetectionHint>,
}

/// Each item of `cheque` with its secret and the sender's hint, opened with
/// the recipient's X25519 `secret`. Fails unless every listed item comes with
/// the secret that signs for it, in the listed order.
pub fn open_cheque(
	secret: &X25519PrivateKey,
	cheque: &NftPurseCheque,
) -> Result<OpenedCheque, CorruptedCheque> {
	if cheque.version != CHEQUE_VERSION {
		return Err(CorruptedCheque::UnknownVersion(cheque.version));
	}
	reject_duplicate_items(&cheque.items)?;
	let entries = decrypt_items(secret, &cheque.encrypted_secrets)?;
	let keys = entries
		.iter()
		.enumerate()
		.map(|(position, entry)| imported_key_at(position, &entry.secret))
		.collect::<Result<Vec<_>, _>>()?;
	validate_metadata_matches_secrets(&cheque.items, &keys)?;
	let hinted = keys.iter().zip(&entries).filter_map(|(imported, entry)| {
		entry.revoke_hint.clone().map(|hint| (imported.key(), hint))
	});
	Ok(OpenedCheque { revoke_hints: hinted.collect(), keys })
}

/// Fails on the first item of `items` listed twice.
fn reject_duplicate_items(items: &[NftPurseItemKey]) -> Result<(), CorruptedCheque> {
	let mut seen = BTreeSet::new();
	let duplicate = items.iter().find(|item| !seen.insert(item.0));
	duplicate.map_or(Ok(()), |item| Err(CorruptedCheque::DuplicateItem(*item)))
}

/// The item entries sealed in `encrypted_secrets`, which is `ephemeral public
/// key ‖ nonce ‖ ciphertext`.
fn decrypt_items(
	secret: &X25519PrivateKey,
	encrypted_secrets: &[u8],
) -> Result<Vec<SealedChequeItem>, CorruptedCheque> {
	let sealed = SealedBox::from_bytes(encrypted_secrets)?;
	let plaintext = Zeroizing::new(sealed.open(secret)?);
	Ok(Vec::<SealedChequeItem>::decode(&mut plaintext.as_slice())?)
}

/// The key the secret at `position` of a cheque signs for, with that secret.
fn imported_key_at(position: usize, secret: &[u8; 64]) -> Result<ImportedItemKey, CorruptedCheque> {
	let secret = ItemSecret::from_bytes(Zeroizing::new(*secret));
	ImportedItemKey::from_secret(secret).map_err(|_| CorruptedCheque::InvalidSecret { position })
}

/// Checks that the cleartext `items` of a cheque are the `keys` its secrets
/// sign for, in the same order. The items are not bound to the ciphertext,
/// so this is what ties them together.
fn validate_metadata_matches_secrets(
	items: &[NftPurseItemKey],
	keys: &[ImportedItemKey],
) -> Result<(), CorruptedCheque> {
	if keys.len() != items.len() {
		return Err(CorruptedCheque::SecretCount { secrets: keys.len(), items: items.len() });
	}
	let mismatch = items.iter().zip(keys).find(|(item, imported)| item.0 != imported.key().0);
	mismatch.map_or(Ok(()), |(item, imported)| {
		Err(CorruptedCheque::KeyMismatch { listed: *item, signs_for: imported.key() })
	})
}

#[cfg(test)]
mod tests;
