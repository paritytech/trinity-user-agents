//! Authenticated, endpoint-bound Media envelopes. This is not a product API.
//!
//! The authority supplies the canonical product's Index(0) account; its signature
//! is deliberately separate from the ephemeral endpoint's packet signatures.
//! Keep `RuntimeSecrets` for the entire runtime, including reconnects. Dropping
//! it destroys the receiver keys and replay state together. Never route a retired
//! endpoint's inbox to its replacement. Authentication alone is not admission:
//! call `RuntimeSecrets::admit_replay` before any effect of an opened packet.

use std::{collections::BTreeMap, time::Duration};

use crate::ProductId;
use hpke::{
	Deserializable, Kem, OpModeR, OpModeS, Serializable, aead::ChaCha20Poly1305, kdf::HkdfSha256,
	kem::X25519HkdfSha256,
};
use parity_scale_codec::{Compact, Decode, Encode};
use rand_core::{OsRng, RngCore};
use schnorrkel::{ExpansionMode, MiniSecretKey, PublicKey, Signature};
use zeroize::Zeroizing;

/// This context cannot be reached through substrate-context raw signing.
pub const ACCOUNT_SIGNING_CONTEXT: &[u8] = b"truapi-media-account-v1";
const PACKET_SIGNING_CONTEXT: &[u8] = b"truapi-media-packet-v1";
const ADVERTISEMENT_PREFIX: &[u8] = b"truapi/media/advertisement/v1";
const ADVERTISEMENT_TOPIC_PREFIX: &[u8] = b"truapi/media/advertisements/v1";
const INBOX_TOPIC_PREFIX: &[u8] = b"truapi/media/inbox/v1";
const PACKET_PREFIX: &[u8] = b"truapi/media/packet/v1";
const HPKE_PREFIX: &[u8] = b"truapi/media/hpke/v1";
const VERSION: u16 = 1;
/// Longest product id an advertisement can name.
pub const MAX_PRODUCT_ID_BYTES: usize = 255;
/// Longest an advertisement can be valid, in seconds.
pub const MAX_ADVERTISEMENT_LIFETIME: u64 = 600;
/// Longest a packet can be valid, in seconds.
pub const MAX_PACKET_LIFETIME: u64 = 60;
/// How far in the future a sender's clock may be, in seconds.
pub const CLOCK_SKEW: u64 = 30;
/// Largest sealed packet, encoded.
pub const MAX_PACKET_BYTES: usize = 128 * 1024;
/// Largest message one packet can carry.
pub const MAX_PLAINTEXT_BYTES: usize = 96 * 1024;
const TAG_BYTES: usize = 16;
/// Largest advertisement before it is signed: the fixed fields, a two-byte
/// compact length and the longest product id.
pub const MAX_UNSIGNED_ADVERTISEMENT_BYTES: usize = 2 + 32 * 5 + 2 + MAX_PRODUCT_ID_BYTES + 16;
/// Largest signed advertisement, encoded.
pub const MAX_ADVERTISEMENT_BYTES: usize = MAX_UNSIGNED_ADVERTISEMENT_BYTES + 64;

type MediaKem = X25519HkdfSha256;
type EncryptionSecret = <MediaKem as Kem>::PrivateKey;

/// Finite, input-independent diagnostics; never carry wire bytes or secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[must_use]
pub enum MediaProtocolError {
	/// The bytes are not the one canonical encoding.
	#[error("invalid media encoding")]
	InvalidEncoding,
	/// The sender speaks another protocol version.
	#[error("unsupported media protocol version")]
	UnsupportedVersion,
	/// The product id is empty, too long or malformed.
	#[error("invalid media product identifier")]
	InvalidProduct,
	/// A public key is not a usable point.
	#[error("invalid media key")]
	InvalidKey,
	/// The network, product or account is not the expected one.
	#[error("media identity does not match")]
	WrongIdentity,
	/// The packet is for, or from, another endpoint.
	#[error("media endpoint does not match")]
	WrongEndpoint,
	/// The expiry does not follow the creation, or follows it by too long.
	#[error("invalid media lifetime")]
	InvalidLifetime,
	/// Created later than the clock skew allows.
	#[error("media timestamp is in the future")]
	Future,
	/// No longer valid.
	#[error("media authorization has expired")]
	Expired,
	/// A time does not fit in 64 bits.
	#[error("media timestamp overflow")]
	TimeOverflow,
	/// The signature does not match.
	#[error("invalid media signature")]
	InvalidSignature,
	/// A field is over its size limit.
	#[error("media size limit exceeded")]
	SizeLimit,
	/// The message could not be encrypted.
	#[error("media encryption failed")]
	Encryption,
	/// The packet is not encrypted for this endpoint, or was changed.
	#[error("media decryption failed")]
	Decryption,
	/// The platform gave no random bytes.
	#[error("media entropy unavailable")]
	EntropyUnavailable,
	/// This packet was admitted before.
	#[error("duplicate media message")]
	Replay,
	/// Too many unexpired packets are remembered to admit another.
	#[error("media replay capacity exhausted")]
	ReplayFull,
	/// The replay memory was created with no room.
	#[error("invalid media replay capacity")]
	InvalidReplayCapacity,
	/// The monotonic clock went backward.
	#[error("media clock moved backward")]
	ClockRegression,
}

type Result<T, E = MediaProtocolError> = std::result::Result<T, E>;

/// Authority-derived route, not a product-selected signing identity.
#[derive(Clone, PartialEq, Eq, derive_more::Debug)]
#[debug("MediaIdentity(<redacted>)")]
pub struct MediaIdentity {
	/// Genesis hash of the People chain.
	pub network: [u8; 32],
	/// The product, as its stack spells it.
	pub product_id: String,
	/// Public key of the product's `Index(0)` account.
	pub account: [u8; 32],
}

impl MediaIdentity {
	/// Fails unless the product id is well formed and the account is a key.
	pub fn validate(&self) -> Result<()> {
		validate_product(&self.product_id)?;
		validate_signing_key(&self.account)?;
		Ok(())
	}
}

/// Exact unsigned advertisement fields in protocol order.
#[derive(Clone, PartialEq, Eq, Encode, derive_more::Debug)]
#[debug("UnsignedAdvertisement(<redacted>)")]
pub struct UnsignedAdvertisement {
	/// Signaling protocol version.
	pub version: u16,
	/// Authenticated network genesis.
	pub network: [u8; 32],
	/// Canonical product identity.
	pub product_id: String,
	/// Authority-derived product account public key.
	pub account: [u8; 32],
	/// Random endpoint identifier scoped to this runtime.
	pub endpoint_id: [u8; 32],
	/// Endpoint's X25519 encryption public key.
	pub encryption_key: [u8; 32],
	/// Endpoint's sr25519 signing public key.
	pub signing_key: [u8; 32],
	/// Advertisement creation time in Unix seconds.
	pub issued_at: u64,
	/// Exclusive expiration time in Unix seconds.
	pub expires_at: u64,
}

impl UnsignedAdvertisement {
	/// Sign these exact bytes under `ACCOUNT_SIGNING_CONTEXT`, using the
	/// authority-derived Index(0) key. No endpoint secret can authorize them.
	pub fn account_signing_input(&self) -> Vec<u8> {
		domain_encoded(ADVERTISEMENT_PREFIX, self)
	}

	/// Attach an independently obtained account signature, checking it before
	/// returning a certificate usable for encryption.
	pub fn authenticate(self, signature: [u8; 64], now: u64) -> Result<VerifiedAdvertisement> {
		let advertisement = MediaAdvertisement { fields: self, signature };
		verify_advertisement(&advertisement, now)?;
		Ok(VerifiedAdvertisement(advertisement))
	}

	fn identity(&self) -> MediaIdentity {
		MediaIdentity {
			network: self.network,
			product_id: self.product_id.clone(),
			account: self.account,
		}
	}

	fn matches_identity(&self, identity: &MediaIdentity) -> bool {
		self.network == identity.network &&
			self.product_id == identity.product_id &&
			self.account == identity.account
	}
}

/// The nested fields encode exactly as the specified flat SCALE record.
/// There is intentionally no unbounded `Decode` implementation.
#[derive(Clone, PartialEq, Eq, Encode, derive_more::Debug)]
#[debug("MediaAdvertisement(<redacted>)")]
pub struct MediaAdvertisement {
	/// What the account signed.
	pub fields: UnsignedAdvertisement,
	/// The account's sr25519 signature.
	pub signature: [u8; 64],
}

/// Authenticated certificate; immutable after validation. Time validity is
/// checked again at every seal/open, since a cached certificate can expire.
#[derive(Clone, derive_more::Debug)]
#[debug("VerifiedAdvertisement(<redacted>)")]
pub struct VerifiedAdvertisement(MediaAdvertisement);

impl VerifiedAdvertisement {
	/// The advertisement with its signature, as sent to peers.
	pub fn advertisement(&self) -> &MediaAdvertisement {
		&self.0
	}

	/// The network, product and account the advertisement was signed for.
	pub fn identity(&self) -> MediaIdentity {
		self.0.fields.identity()
	}

	/// Whether both name one endpoint with the same keys, whatever the time
	/// either is valid for.
	pub fn same_endpoint(&self, other: &Self) -> bool {
		let left = &self.0.fields;
		let right = &other.0.fields;
		left.network == right.network &&
			left.product_id == right.product_id &&
			left.account == right.account &&
			left.endpoint_id == right.endpoint_id &&
			left.encryption_key == right.encryption_key &&
			left.signing_key == right.signing_key
	}
}

/// Not cloneable, serializable, or exportable. HPKE's X25519 private key and
/// schnorrkel's keypair zeroize on drop; temporary key material is zeroized too.
/// Replay state has no reset API and cannot outlive these particular keys.
#[derive(derive_more::Debug)]
#[debug("RuntimeSecrets(<redacted>)")]
pub struct RuntimeSecrets {
	identity: MediaIdentity,
	endpoint_id: [u8; 32],
	encryption_secret: EncryptionSecret,
	encryption_key: [u8; 32],
	signing: schnorrkel::Keypair,
	replay: ReplayWindow,
}

impl RuntimeSecrets {
	/// Fresh keys and endpoint id for `identity`, remembering up to
	/// `replay_capacity` unexpired packets.
	pub fn generate(identity: MediaIdentity, replay_capacity: usize) -> Result<Self> {
		identity.validate()?;
		if replay_capacity == 0 {
			return Err(MediaProtocolError::InvalidReplayCapacity);
		}
		let mut seed = Zeroizing::new([0; 32]);
		OsRng
			.try_fill_bytes(&mut *seed)
			.map_err(|_| MediaProtocolError::EntropyUnavailable)?;
		let (encryption_secret, encryption_public) = MediaKem::derive_keypair(&*seed);
		OsRng
			.try_fill_bytes(&mut *seed)
			.map_err(|_| MediaProtocolError::EntropyUnavailable)?;
		let signing = MiniSecretKey::from_bytes(&*seed)
			.map_err(|_| MediaProtocolError::InvalidKey)?
			.expand_to_keypair(ExpansionMode::Ed25519);
		Ok(Self {
			identity,
			endpoint_id: random_id()?,
			encryption_secret,
			encryption_key: encryption_public.to_bytes().into(),
			signing,
			replay: ReplayWindow {
				capacity: replay_capacity,
				entries: BTreeMap::new(),
				last_now: 0,
			},
		})
	}

	/// Renewal changes only the signed lifetime, never the runtime's identity,
	/// endpoint, or encryption/signing keys.
	pub fn unsigned_advertisement(
		&self,
		issued_at: u64,
		expires_at: u64,
	) -> Result<UnsignedAdvertisement> {
		validate_lifetime(issued_at, expires_at, MAX_ADVERTISEMENT_LIFETIME)?;
		Ok(UnsignedAdvertisement {
			version: VERSION,
			network: self.identity.network,
			product_id: self.identity.product_id.clone(),
			account: self.identity.account,
			endpoint_id: self.endpoint_id,
			encryption_key: self.encryption_key,
			signing_key: self.signing.public.to_bytes(),
			issued_at,
			expires_at,
		})
	}

	/// Separate admission step after authentication and before all effects.
	/// The opened token is tied to the receiver epoch and cannot be forged or
	/// modified through this module's API.
	pub fn admit_replay(&mut self, packet: &OpenedPacket, now: u64) -> Result<()> {
		if packet.recipient_endpoint != self.endpoint_id {
			return Err(MediaProtocolError::WrongEndpoint);
		}
		self.replay.admit(
			ReplayKey {
				account: packet.sender.0.fields.account,
				endpoint: packet.sender.0.fields.endpoint_id,
				message: packet.message_id,
			},
			packet.expires_at,
			now,
		)
	}

	fn validate_local(&self, advertisement: &VerifiedAdvertisement, now: u64) -> Result<()> {
		let fields = &advertisement.0.fields;
		if !fields.matches_identity(&self.identity) {
			return Err(MediaProtocolError::WrongIdentity);
		}
		if fields.endpoint_id != self.endpoint_id ||
			fields.encryption_key != self.encryption_key ||
			fields.signing_key != self.signing.public.to_bytes()
		{
			return Err(MediaProtocolError::WrongEndpoint);
		}
		validate_time(fields.issued_at, fields.expires_at, MAX_ADVERTISEMENT_LIFETIME, now)
	}
}

/// Authority-side certification gate before signing: the expected identity
/// must be independently derived from the canonical product and Index(0).
pub fn validate_unsigned_advertisement(
	fields: &UnsignedAdvertisement,
	expected: &MediaIdentity,
	now: u64,
) -> Result<()> {
	expected.validate()?;
	if !fields.matches_identity(expected) {
		return Err(MediaProtocolError::WrongIdentity);
	}
	validate_unsigned_fields(fields, now)?;
	Ok(())
}

/// Bounded canonical SCALE input for the host-private certification request.
/// Signing authorities must never decode it using an unbounded derived codec.
pub fn decode_unsigned_advertisement(
	bytes: &[u8],
	expected: &MediaIdentity,
	now: u64,
) -> Result<UnsignedAdvertisement> {
	if bytes.len() > MAX_UNSIGNED_ADVERTISEMENT_BYTES {
		return Err(MediaProtocolError::SizeLimit);
	}
	let mut input = bytes;
	let fields = decode_unsigned_fields(&mut input)?;
	if !input.is_empty() {
		return Err(MediaProtocolError::InvalidEncoding);
	}
	validate_unsigned_advertisement(&fields, expected, now)?;
	Ok(fields)
}

/// Strict, size-bounded SCALE decoding followed by exact route and account
/// authentication. Expected identity must come from trusted peer resolution.
pub fn decode_advertisement(
	bytes: &[u8],
	expected: &MediaIdentity,
	now: u64,
) -> Result<VerifiedAdvertisement> {
	if bytes.len() > MAX_ADVERTISEMENT_BYTES {
		return Err(MediaProtocolError::SizeLimit);
	}
	expected.validate()?;
	let mut input = bytes;
	let advertisement = decode_advertisement_fields(&mut input)?;
	if !input.is_empty() {
		return Err(MediaProtocolError::InvalidEncoding);
	}
	if !advertisement.fields.matches_identity(expected) {
		return Err(MediaProtocolError::WrongIdentity);
	}
	verify_advertisement(&advertisement, now)?;
	Ok(VerifiedAdvertisement(advertisement))
}

/// The Statement Store topic `identity` publishes its advertisements under.
pub fn advertisement_topic(identity: &MediaIdentity) -> Result<[u8; 32]> {
	identity.validate()?;
	Ok(sp_crypto_hashing::blake2_256(&domain_encoded(
		ADVERTISEMENT_TOPIC_PREFIX,
		&(&identity.network, identity.product_id.as_str(), &identity.account),
	)))
}

/// The Statement Store topic packets for one endpoint of `identity` are sent
/// under.
pub fn inbox_topic(identity: &MediaIdentity, endpoint_id: &[u8; 32]) -> Result<[u8; 32]> {
	identity.validate()?;
	nonzero(endpoint_id)?;
	Ok(sp_crypto_hashing::blake2_256(&domain_encoded(
		INBOX_TOPIC_PREFIX,
		&(&identity.network, identity.product_id.as_str(), &identity.account, endpoint_id),
	)))
}

#[derive(Encode, derive_more::Debug)]
#[debug("PacketHeader(<redacted>)")]
struct PacketHeader {
	version: u16,
	sender: MediaAdvertisement,
	recipient_account: [u8; 32],
	recipient_endpoint: [u8; 32],
	message_id: [u8; 32],
	issued_at: u64,
	expires_at: u64,
}

#[derive(Encode, derive_more::Debug)]
#[debug("SealedPacket(<redacted>)")]
struct SealedPacket<'a> {
	header: PacketHeader,
	encapsulated_key: [u8; 32],
	ciphertext: &'a [u8],
	signature: [u8; 64],
}

impl SealedPacket<'_> {
	fn signing_input(&self) -> Vec<u8> {
		domain_encoded(PACKET_PREFIX, &(&self.header, &self.encapsulated_key, &self.ciphertext))
	}
}

/// Seal only to an authenticated, current certificate on the same product and
/// network. A new message ID and RFC 9180 base-mode encapsulation are generated
/// for each packet. Lifetime is explicit, never silently clamped.
pub fn seal_packet(
	keys: &RuntimeSecrets,
	sender: &VerifiedAdvertisement,
	recipient: &VerifiedAdvertisement,
	plaintext: &[u8],
	now: u64,
	expires_at: u64,
) -> Result<Vec<u8>> {
	if plaintext.len() > MAX_PLAINTEXT_BYTES {
		return Err(MediaProtocolError::SizeLimit);
	}
	keys.validate_local(sender, now)?;
	let recipient_fields = &recipient.0.fields;
	validate_route(recipient_fields, &keys.identity)?;
	validate_time(
		recipient_fields.issued_at,
		recipient_fields.expires_at,
		MAX_ADVERTISEMENT_LIFETIME,
		now,
	)?;
	validate_time(now, expires_at, MAX_PACKET_LIFETIME, now)?;
	if expires_at > sender.0.fields.expires_at || expires_at > recipient_fields.expires_at {
		return Err(MediaProtocolError::InvalidLifetime);
	}
	let header = PacketHeader {
		version: VERSION,
		sender: sender.0.clone(),
		recipient_account: recipient_fields.account,
		recipient_endpoint: recipient_fields.endpoint_id,
		message_id: random_id()?,
		issued_at: now,
		expires_at,
	};
	let recipient_key = <MediaKem as Kem>::PublicKey::from_bytes(&recipient_fields.encryption_key)
		.map_err(|_| MediaProtocolError::InvalidKey)?;
	let (encapsulated_key, ciphertext) =
		hpke::single_shot_seal::<ChaCha20Poly1305, HkdfSha256, MediaKem, _>(
			&OpModeS::Base,
			&recipient_key,
			&hpke_info(&header),
			plaintext,
			&header.encode(),
			&mut OsRng,
		)
		.map_err(|_| MediaProtocolError::Encryption)?;
	let packet = SealedPacket {
		header,
		encapsulated_key: encapsulated_key.to_bytes().into(),
		ciphertext: &ciphertext,
		signature: [0; 64],
	};
	let mut bytes = packet.signing_input();
	let signature = keys.signing.sign_simple(PACKET_SIGNING_CONTEXT, &bytes).to_bytes();
	// Reuse the signature input's allocation as the wire packet.
	bytes.drain(..PACKET_PREFIX.len());
	signature.encode_to(&mut bytes);
	if bytes.len() > MAX_PACKET_BYTES {
		return Err(MediaProtocolError::SizeLimit);
	}
	Ok(bytes)
}

/// Private authenticated plaintext, still requiring replay admission. Getters
/// preserve the admission token's identity, expiry, and message ID unchanged.
#[derive(derive_more::Debug)]
#[debug("OpenedPacket(<redacted>)")]
pub struct OpenedPacket {
	sender: VerifiedAdvertisement,
	message_id: [u8; 32],
	expires_at: u64,
	plaintext: Zeroizing<Vec<u8>>,
	recipient_endpoint: [u8; 32],
}

impl OpenedPacket {
	/// Who sent the packet.
	#[cfg(test)]
	pub fn sender(&self) -> &VerifiedAdvertisement {
		&self.sender
	}
	/// When the packet stops being valid, in Unix seconds.
	pub fn expires_at(&self) -> u64 {
		self.expires_at
	}
	/// The message.
	#[cfg(test)]
	pub fn plaintext(&self) -> &[u8] {
		&self.plaintext
	}

	/// Consume only after `RuntimeSecrets::admit_replay` succeeds. Transfers the
	/// private plaintext allocation without copying or removing zeroization.
	pub fn into_message(self) -> AuthenticatedMediaMessage {
		AuthenticatedMediaMessage {
			sender: self.sender,
			expires_at: self.expires_at,
			plaintext: self.plaintext,
		}
	}
}

/// A message whose sender is verified and whose packet was never seen before.
///
/// Neither `Debug` nor `Clone`, since the plaintext is private and moves once.
pub struct AuthenticatedMediaMessage {
	/// Who sent it.
	pub sender: VerifiedAdvertisement,
	/// When its packet stops being valid, in Unix seconds.
	pub expires_at: u64,
	/// The message.
	pub plaintext: Zeroizing<Vec<u8>>,
}

/// All envelope checks and signatures precede decryption. No unsealed fallback.
/// The caller must not turn plaintext into effects until replay admission wins.
pub fn open_packet(
	keys: &RuntimeSecrets,
	local: &VerifiedAdvertisement,
	bytes: &[u8],
	now: u64,
) -> Result<OpenedPacket> {
	keys.validate_local(local, now)?;
	let packet = decode_packet(bytes)?;
	let header = &packet.header;
	if header.version != VERSION {
		return Err(MediaProtocolError::UnsupportedVersion);
	}
	if header.recipient_account != keys.identity.account {
		return Err(MediaProtocolError::WrongIdentity);
	}
	if header.recipient_endpoint != keys.endpoint_id {
		return Err(MediaProtocolError::WrongEndpoint);
	}
	validate_route(&header.sender.fields, &keys.identity)?;
	validate_time(header.issued_at, header.expires_at, MAX_PACKET_LIFETIME, now)?;
	if header.expires_at > header.sender.fields.expires_at ||
		header.expires_at > local.0.fields.expires_at
	{
		return Err(MediaProtocolError::InvalidLifetime);
	}
	nonzero(&header.message_id)?;
	verify_advertisement(&header.sender, now)?;
	let signing_key = validate_signing_key(&header.sender.fields.signing_key)?;
	let signature = Signature::from_bytes(&packet.signature)
		.map_err(|_| MediaProtocolError::InvalidSignature)?;
	signing_key
		.verify_simple(PACKET_SIGNING_CONTEXT, &packet.signing_input(), &signature)
		.map_err(|_| MediaProtocolError::InvalidSignature)?;
	validate_encryption_key(&packet.encapsulated_key)?;
	let encapsulated_key = <MediaKem as Kem>::EncappedKey::from_bytes(&packet.encapsulated_key)
		.map_err(|_| MediaProtocolError::InvalidKey)?;
	let plaintext = Zeroizing::new(
		hpke::single_shot_open::<ChaCha20Poly1305, HkdfSha256, MediaKem>(
			&OpModeR::Base,
			&keys.encryption_secret,
			&encapsulated_key,
			&hpke_info(header),
			packet.ciphertext,
			&header.encode(),
		)
		.map_err(|_| MediaProtocolError::Decryption)?,
	);
	Ok(OpenedPacket {
		sender: VerifiedAdvertisement(packet.header.sender),
		message_id: packet.header.message_id,
		expires_at: packet.header.expires_at,
		plaintext,
		recipient_endpoint: packet.header.recipient_endpoint,
	})
}

fn hpke_info(header: &PacketHeader) -> Vec<u8> {
	let sender = &header.sender.fields;
	domain_encoded(
		HPKE_PREFIX,
		&(
			&sender.network,
			sender.product_id.as_str(),
			&sender.account,
			&sender.endpoint_id,
			&header.recipient_account,
			&header.recipient_endpoint,
		),
	)
}

fn domain_encoded(prefix: &[u8], value: &impl Encode) -> Vec<u8> {
	let mut bytes = Vec::with_capacity(prefix.len() + value.size_hint());
	bytes.extend_from_slice(prefix);
	value.encode_to(&mut bytes);
	bytes
}

fn verify_advertisement(advertisement: &MediaAdvertisement, now: u64) -> Result<()> {
	let fields = &advertisement.fields;
	let account = validate_unsigned_fields(fields, now)?;
	let signature = Signature::from_bytes(&advertisement.signature)
		.map_err(|_| MediaProtocolError::InvalidSignature)?;
	account
		.verify_simple(ACCOUNT_SIGNING_CONTEXT, &fields.account_signing_input(), &signature)
		.map_err(|_| MediaProtocolError::InvalidSignature)
}

fn validate_unsigned_fields(fields: &UnsignedAdvertisement, now: u64) -> Result<PublicKey> {
	if fields.version != VERSION {
		return Err(MediaProtocolError::UnsupportedVersion);
	}
	validate_product(&fields.product_id)?;
	nonzero(&fields.endpoint_id)?;
	let account = validate_signing_key(&fields.account)?;
	validate_signing_key(&fields.signing_key)?;
	validate_encryption_key(&fields.encryption_key)?;
	validate_time(fields.issued_at, fields.expires_at, MAX_ADVERTISEMENT_LIFETIME, now)?;
	Ok(account)
}

fn validate_product(product: &str) -> Result<()> {
	if product.is_empty() || product.len() > MAX_PRODUCT_ID_BYTES {
		return Err(MediaProtocolError::InvalidProduct);
	}
	let normalized: ProductId = product.parse().map_err(|_| MediaProtocolError::InvalidProduct)?;
	if normalized.as_str() != product {
		return Err(MediaProtocolError::InvalidProduct);
	}
	Ok(())
}

fn validate_route(fields: &UnsignedAdvertisement, identity: &MediaIdentity) -> Result<()> {
	if fields.network != identity.network || fields.product_id != identity.product_id {
		return Err(MediaProtocolError::WrongIdentity);
	}
	Ok(())
}

fn nonzero(bytes: &[u8; 32]) -> Result<()> {
	if bytes == &[0; 32] { Err(MediaProtocolError::InvalidKey) } else { Ok(()) }
}

fn validate_signing_key(bytes: &[u8; 32]) -> Result<PublicKey> {
	nonzero(bytes)?;
	PublicKey::from_bytes(bytes).map_err(|_| MediaProtocolError::InvalidKey)
}

fn validate_encryption_key(bytes: &[u8; 32]) -> Result<()> {
	// This scalar is public, used only to detect non-contributory (low-order)
	// public keys, including their RFC 7748 aliases. Preserve RFC 7748's
	// permissive field decoding; HPKE stays inside the maintained crate.
	let validation_scalar = x25519_dalek::StaticSecret::from([0x42; 32]);
	if !validation_scalar
		.diffie_hellman(&x25519_dalek::PublicKey::from(*bytes))
		.was_contributory()
	{
		return Err(MediaProtocolError::InvalidKey);
	}
	Ok(())
}

/// A random identifier, never all zero.
pub fn random_id() -> Result<[u8; 32]> {
	let mut id = [0; 32];
	OsRng
		.try_fill_bytes(&mut id)
		.map_err(|_| MediaProtocolError::EntropyUnavailable)?;
	nonzero(&id)?;
	Ok(id)
}

fn validate_lifetime(issued: u64, expires: u64, max_lifetime: u64) -> Result<()> {
	let lifetime = expires.checked_sub(issued).ok_or(MediaProtocolError::InvalidLifetime)?;
	if lifetime == 0 || lifetime > max_lifetime {
		return Err(MediaProtocolError::InvalidLifetime);
	}
	expires.checked_add(CLOCK_SKEW).ok_or(MediaProtocolError::TimeOverflow)?;
	Ok(())
}

fn validate_time(issued: u64, expires: u64, max_lifetime: u64, now: u64) -> Result<()> {
	validate_lifetime(issued, expires, max_lifetime)?;
	if issued > now.checked_add(CLOCK_SKEW).ok_or(MediaProtocolError::TimeOverflow)? {
		return Err(MediaProtocolError::Future);
	}
	if now > expires.checked_add(CLOCK_SKEW).ok_or(MediaProtocolError::TimeOverflow)? {
		return Err(MediaProtocolError::Expired);
	}
	Ok(())
}

fn decode<T: Decode>(input: &mut &[u8]) -> Result<T> {
	T::decode(input).map_err(|_| MediaProtocolError::InvalidEncoding)
}

/// Takes a length-prefixed run of at most `max` bytes off `input`.
///
/// Checks the length before any allocation, and rejects one that is not
/// minimally encoded.
pub fn decode_bounded_bytes<'a>(input: &mut &'a [u8], max: usize) -> Result<&'a [u8]> {
	let length = decode::<Compact<u32>>(input)?.0 as usize;
	if length > max {
		return Err(MediaProtocolError::SizeLimit);
	}
	if length > input.len() {
		return Err(MediaProtocolError::InvalidEncoding);
	}
	let (bytes, rest) = input.split_at(length);
	*input = rest;
	Ok(bytes)
}

fn decode_unsigned_fields(input: &mut &[u8]) -> Result<UnsignedAdvertisement> {
	let version = decode(input)?;
	let network = decode(input)?;
	let product_id = std::str::from_utf8(decode_bounded_bytes(input, MAX_PRODUCT_ID_BYTES)?)
		.map_err(|_| MediaProtocolError::InvalidEncoding)?
		.to_owned();
	Ok(UnsignedAdvertisement {
		version,
		network,
		product_id,
		account: decode(input)?,
		endpoint_id: decode(input)?,
		encryption_key: decode(input)?,
		signing_key: decode(input)?,
		issued_at: decode(input)?,
		expires_at: decode(input)?,
	})
}

fn decode_advertisement_fields(input: &mut &[u8]) -> Result<MediaAdvertisement> {
	Ok(MediaAdvertisement { fields: decode_unsigned_fields(input)?, signature: decode(input)? })
}

fn decode_packet(bytes: &[u8]) -> Result<SealedPacket<'_>> {
	if bytes.len() > MAX_PACKET_BYTES {
		return Err(MediaProtocolError::SizeLimit);
	}
	let mut input = bytes;
	let header = PacketHeader {
		version: decode(&mut input)?,
		sender: decode_advertisement_fields(&mut input)?,
		recipient_account: decode(&mut input)?,
		recipient_endpoint: decode(&mut input)?,
		message_id: decode(&mut input)?,
		issued_at: decode(&mut input)?,
		expires_at: decode(&mut input)?,
	};
	let encapsulated_key = decode(&mut input)?;
	let ciphertext = decode_bounded_bytes(&mut input, MAX_PLAINTEXT_BYTES + TAG_BYTES)?;
	if ciphertext.len() < TAG_BYTES {
		return Err(MediaProtocolError::InvalidEncoding);
	}
	let signature = decode(&mut input)?;
	if !input.is_empty() {
		return Err(MediaProtocolError::InvalidEncoding);
	}
	Ok(SealedPacket { header, encapsulated_key, ciphertext, signature })
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct ReplayKey {
	account: [u8; 32],
	endpoint: [u8; 32],
	message: [u8; 32],
}

/// Private to the runtime secrets so replay history cannot accidentally be
/// replaced while continuing to accept ciphertext addressed to the same keys.
struct ReplayWindow {
	capacity: usize,
	entries: BTreeMap<ReplayKey, u64>,
	last_now: u64,
}

impl ReplayWindow {
	fn admit(&mut self, key: ReplayKey, expires: u64, now: u64) -> Result<()> {
		if now < self.last_now {
			return Err(MediaProtocolError::ClockRegression);
		}
		let retain_through =
			expires.checked_add(CLOCK_SKEW).ok_or(MediaProtocolError::TimeOverflow)?;
		if now > retain_through {
			return Err(MediaProtocolError::Expired);
		}
		self.last_now = now;
		self.entries.retain(|_, expiry| *expiry >= now);
		if self.entries.contains_key(&key) {
			return Err(MediaProtocolError::Replay);
		}
		if self.entries.len() >= self.capacity {
			return Err(MediaProtocolError::ReplayFull);
		}
		self.entries.insert(key, retain_through);
		Ok(())
	}
}

/// UTC anchored to a caller-supplied monotonic clock. Wall-clock rollback never
/// extends expiry; forward corrections become the new anchor. Monotonic values
/// are elapsed durations from a stable caller-owned origin, not wall timestamps.
#[derive(Debug)]
pub struct EffectiveClock {
	anchor_wall: u64,
	anchor_monotonic: Duration,
	last_monotonic: Duration,
}

impl EffectiveClock {
	/// Starts at `wall`, read at the same moment as `monotonic`.
	pub fn new(wall: u64, monotonic: Duration) -> Self {
		Self { anchor_wall: wall, anchor_monotonic: monotonic, last_monotonic: monotonic }
	}

	/// The time in Unix seconds, never earlier than the last answer.
	pub fn now(&mut self, wall: u64, monotonic: Duration) -> Result<u64> {
		if monotonic < self.last_monotonic {
			return Err(MediaProtocolError::ClockRegression);
		}
		let elapsed = monotonic
			.checked_sub(self.anchor_monotonic)
			.ok_or(MediaProtocolError::ClockRegression)?;
		let advanced = self
			.anchor_wall
			.checked_add(elapsed.as_secs())
			.ok_or(MediaProtocolError::TimeOverflow)?;
		self.last_monotonic = monotonic;
		if wall > advanced {
			self.anchor_wall = wall;
			self.anchor_monotonic = monotonic;
			Ok(wall)
		} else {
			Ok(advanced)
		}
	}
}

#[cfg(test)]
mod tests;
