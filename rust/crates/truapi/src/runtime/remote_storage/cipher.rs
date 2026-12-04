//! [`BlobCipher`]: how a product's files and directories are encrypted before
//! any backend sees them.
//!
//! Directory and manifest blobs are sealed with XChaCha20-Poly1305 under a
//! random nonce written in front of the ciphertext. File content is encrypted
//! with the XChaCha20 keystream under a random nonce per file, kept in the
//! manifest's `encryption_params`. The keystream keeps each chunk at
//! [`CHUNK_SIZE`] bytes and lets any chunk be decrypted alone, so ranged reads
//! need no other chunk. Content is not authenticated by the cipher: every
//! chunk is checked against its id in the manifest, and the manifest is
//! sealed.

use chacha20::{
	XChaCha20,
	cipher::{KeyIvInit, StreamCipher, StreamCipherSeek},
};
use chacha20poly1305::{
	XChaCha20Poly1305, XNonce,
	aead::{Aead, KeyInit},
};

use super::format::CHUNK_SIZE;

/// Length of an XChaCha20 nonce.
const NONCE_LEN: usize = 24;

/// Length of the Poly1305 tag a sealed blob carries.
const TAG_LEN: usize = 16;

/// Version byte of [`ContentKey::encryption_params`].
const CONTENT_PARAMS_VERSION: u8 = 1;

/// Bytes sealing adds to a blob.
pub const SEAL_OVERHEAD: u64 = (NONCE_LEN + TAG_LEN) as u64;

/// Why a blob or a file's parameters could not be decrypted.
#[derive(Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[must_use]
pub enum CipherError {
	/// The blob was not sealed with this key, or was changed since.
	#[display("the blob does not open with the product's key")]
	Unauthentic,
	/// The manifest's encryption parameters are not ones this cipher writes.
	#[display("unknown encryption parameters")]
	UnknownParameters,
	/// The system has no randomness to draw a nonce from.
	#[display("no randomness for a nonce")]
	NoRandomness,
}

/// A product's encryption key.
pub struct BlobCipher {
	key: [u8; 32],
}

impl BlobCipher {
	/// The cipher for `key`, the product's encryption key.
	pub fn new(key: [u8; 32]) -> Self {
		Self { key }
	}

	/// `blob` sealed under a fresh nonce, the nonce first.
	pub fn seal(&self, blob: &[u8]) -> Result<Vec<u8>, CipherError> {
		let nonce = random_nonce()?;
		let sealed = XChaCha20Poly1305::new(&self.key.into())
			.encrypt(XNonce::from_slice(&nonce), blob)
			.expect("sealing a blob in memory cannot fail");
		Ok([nonce.as_slice(), &sealed].concat())
	}

	/// The blob [`Self::seal`] sealed into `sealed`.
	pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, CipherError> {
		let (nonce, ciphertext) =
			sealed.split_at_checked(NONCE_LEN).ok_or(CipherError::Unauthentic)?;
		XChaCha20Poly1305::new(&self.key.into())
			.decrypt(XNonce::from_slice(nonce), ciphertext)
			.map_err(|_| CipherError::Unauthentic)
	}

	/// A new key for one file's content.
	pub fn new_content_key(&self) -> Result<ContentKey<'_>, CipherError> {
		Ok(ContentKey { key: &self.key, nonce: random_nonce()? })
	}

	/// The content key a manifest's `encryption_params` name.
	pub fn content_key(&self, encryption_params: &[u8]) -> Result<ContentKey<'_>, CipherError> {
		match encryption_params.split_first() {
			Some((&CONTENT_PARAMS_VERSION, nonce)) => {
				let nonce: [u8; NONCE_LEN] =
					nonce.try_into().map_err(|_| CipherError::UnknownParameters)?;
				Ok(ContentKey { key: &self.key, nonce })
			},
			_ => Err(CipherError::UnknownParameters),
		}
	}
}

/// The key and nonce one file's content is encrypted with.
pub struct ContentKey<'cipher> {
	key: &'cipher [u8; 32],
	nonce: [u8; NONCE_LEN],
}

impl ContentKey<'_> {
	/// What the manifest records so the content can be decrypted again.
	pub fn encryption_params(&self) -> Vec<u8> {
		[[CONTENT_PARAMS_VERSION].as_slice(), &self.nonce].concat()
	}

	/// Encrypt or decrypt, in place, the chunk at `index`. The keystream is
	/// its own inverse.
	pub fn apply(&self, index: u64, chunk: &mut [u8]) {
		let mut keystream = XChaCha20::new(self.key.into(), &self.nonce.into());
		keystream.seek(index * CHUNK_SIZE as u64);
		keystream.apply_keystream(chunk);
	}
}

fn random_nonce() -> Result<[u8; NONCE_LEN], CipherError> {
	let mut nonce = [0u8; NONCE_LEN];
	getrandom::getrandom(&mut nonce).map_err(|_| CipherError::NoRandomness)?;
	Ok(nonce)
}

#[cfg(test)]
mod tests;
