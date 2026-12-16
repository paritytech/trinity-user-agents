//! Signing for calls with the wallet's own keys.

use parity_scale_codec::Encode;
use truapi::latest;

use super::WalletAccountHolder;
use crate::{
	host_logic::{
		media_protocol::{
			ACCOUNT_SIGNING_CONTEXT, MAX_PRODUCT_ID_BYTES, MediaIdentity, UnsignedAdvertisement,
			decode_unsigned_advertisement, validate_unsigned_advertisement,
		},
		statement_store::sign_statement_fields,
	},
	platform::ProductId,
	runtime::authority::{AuthorityError, AuthoritySession, media_statement_fields},
	unix_time::current_unix_secs,
};

impl WalletAccountHolder {
	/// Sign `advertisement` with the `Index(0)` account of the product it
	/// names, or fail `Rejected` when it names another account or network, or
	/// a product under an id the stack does not serve it under.
	pub fn sign_media_advertisement(
		&self,
		session: &AuthoritySession,
		advertisement: &UnsignedAdvertisement,
	) -> Result<[u8; 64], AuthorityError> {
		self.sign_checked_advertisement(session, &advertisement.product_id, |identity| {
			validate_unsigned_advertisement(advertisement, identity, current_unix_secs())
				.ok()
				.map(|()| advertisement.clone())
		})
	}

	/// Like [`Self::sign_media_advertisement`], for the bytes a paired host
	/// sent for `product_id`.
	pub fn sign_encoded_media_advertisement(
		&self,
		session: &AuthoritySession,
		product_id: &str,
		advertisement: &[u8],
	) -> Result<[u8; 64], AuthorityError> {
		self.sign_checked_advertisement(session, product_id, |identity| {
			decode_unsigned_advertisement(advertisement, identity, current_unix_secs()).ok()
		})
	}

	fn sign_checked_advertisement(
		&self,
		session: &AuthoritySession,
		product_id: &str,
		check: impl FnOnce(&MediaIdentity) -> Option<UnsignedAdvertisement>,
	) -> Result<[u8; 64], AuthorityError> {
		if product_id.len() > MAX_PRODUCT_ID_BYTES {
			return Err(AuthorityError::Rejected);
		}
		let named = product_id.parse::<ProductId>().map_err(|_| AuthorityError::Rejected)?;
		let served = self.serve(named).map_err(|_| AuthorityError::Rejected)?;
		if served.as_str() != product_id {
			return Err(AuthorityError::Rejected);
		}
		let slot_zero = latest::ProductAccountId {
			dot_ns_identifier: served.into_inner(),
			derivation_index: latest::DerivationIndex::Index(0),
		};
		self.with_keys(session, |keys| {
			let keypair = keys.product_keypair(&slot_zero)?;
			let identity = MediaIdentity {
				network: self.services.stack().chains().people,
				product_id: product_id.to_owned(),
				account: keypair.public.to_bytes(),
			};
			let advertisement = check(&identity).ok_or(AuthorityError::Rejected)?;
			Ok(keypair
				.secret
				.sign_simple(
					ACCOUNT_SIGNING_CONTEXT,
					&advertisement.account_signing_input(),
					&keypair.public,
				)
				.to_bytes())
		})
	}

	/// See [`crate::runtime::authority::AccountHolder::sign_media_statement`].
	pub fn sign_media_packet(
		&self,
		session: &AuthoritySession,
		payload: Vec<u8>,
		topics: Vec<[u8; 32]>,
		expires_at: u64,
	) -> Result<Vec<u8>, AuthorityError> {
		let fields = media_statement_fields(payload, topics, expires_at)?;
		self.with_keys(session, |keys| {
			let keypair = keys.identity_keypair()?;
			sign_statement_fields(keypair.secret.to_bytes(), keypair.public.to_bytes(), fields)
				.map(|fields| fields.encode())
				.map_err(|error| AuthorityError::Unknown { reason: error.to_string() })
		})
	}
}
