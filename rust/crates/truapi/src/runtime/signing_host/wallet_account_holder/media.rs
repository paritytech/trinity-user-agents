//! Fixed-domain endpoint certification and Media statements signed by this wallet.

use schnorrkel::Keypair;
use truapi::latest::{DerivationIndex, ProductAccountId};

use super::{WalletAccountHolder, WalletKeys};
use crate::{
	host_logic::media_protocol::{
		ACCOUNT_SIGNING_CONTEXT, MAX_UNSIGNED_ADVERTISEMENT_BYTES, MediaIdentity,
		UnsignedAdvertisement, decode_unsigned_advertisement, validate_unsigned_advertisement,
	},
	runtime::{
		authority::{AuthorityError, AuthoritySession, media_statement_fields, sign_media_fields},
		media_identity::canonical_product,
	},
	unix_time::current_unix_secs,
};

impl WalletAccountHolder {
	fn media_account(
		&self,
		keys: &WalletKeys,
		product_id: &str,
	) -> Result<(MediaIdentity, Keypair), AuthorityError> {
		let account = ProductAccountId {
			dot_ns_identifier: canonical_product(product_id)?,
			derivation_index: DerivationIndex::Index(0),
		};
		let keypair = keys.product_keypair(&account)?;
		let identity = MediaIdentity {
			network: self.services.statement_store.genesis_hash(),
			product_id: product_id.to_string(),
			account: keypair.public.to_bytes(),
		};
		Ok((identity, keypair))
	}

	pub(super) fn certify_local_media_endpoint(
		&self,
		session: &AuthoritySession,
		unsigned: UnsignedAdvertisement,
	) -> Result<[u8; 64], AuthorityError> {
		self.with_keys(session, |keys| {
			let (expected, keypair) = self.media_account(keys, &unsigned.product_id)?;
			validate_unsigned_advertisement(&unsigned, &expected, current_unix_secs())
				.map_err(|_| AuthorityError::Rejected)?;
			Ok(sign_advertisement(&keypair, &unsigned))
		})
	}

	/// Do not trust the request's label or the supplied account to select a key:
	/// derive the outer product's Index(0) and require the payload to bind to it.
	pub(in crate::runtime) fn certify_encoded_media_endpoint(
		&self,
		session: &AuthoritySession,
		product_id: &str,
		payload: &[u8],
	) -> Result<[u8; 64], AuthorityError> {
		self.with_keys(session, |keys| {
			if payload.len() > MAX_UNSIGNED_ADVERTISEMENT_BYTES {
				return Err(AuthorityError::Rejected);
			}
			let (expected, keypair) = self.media_account(keys, product_id)?;
			let unsigned = decode_unsigned_advertisement(payload, &expected, current_unix_secs())
				.map_err(|_| AuthorityError::Rejected)?;
			Ok(sign_advertisement(&keypair, &unsigned))
		})
	}

	pub(super) fn sign_local_media_statement(
		&self,
		session: &AuthoritySession,
		payload: Vec<u8>,
		topics: Vec<[u8; 32]>,
		expires_at: u64,
	) -> Result<Vec<u8>, AuthorityError> {
		let fields = media_statement_fields(payload, topics, expires_at)?;
		self.with_keys(session, |keys| {
			let keypair = keys.identity_keypair()?;
			sign_media_fields(keypair.secret.to_bytes(), keypair.public.to_bytes(), fields)
		})
	}
}

fn sign_advertisement(keypair: &Keypair, unsigned: &UnsignedAdvertisement) -> [u8; 64] {
	keypair
		.secret
		.sign_simple(ACCOUNT_SIGNING_CONTEXT, &unsigned.account_signing_input(), &keypair.public)
		.to_bytes()
}
