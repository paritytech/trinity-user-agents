use super::{BlobCipher, CipherError, SEAL_OVERHEAD};
use crate::runtime::remote_storage::format::CHUNK_SIZE;

fn cipher() -> BlobCipher {
	BlobCipher::new([7; 32])
}

#[test]
fn a_sealed_blob_opens_to_the_same_bytes() {
	let cipher = cipher();
	let sealed = cipher.seal(b"directory").unwrap();
	assert_eq!(sealed.len() as u64, 9 + SEAL_OVERHEAD, "the tree budgets reads by this overhead");
	assert_eq!(cipher.open(&sealed), Ok(b"directory".to_vec()));
	assert_ne!(
		cipher.seal(b"directory").unwrap(),
		sealed,
		"every seal draws a new nonce, so identical blobs of two writes differ"
	);
}

#[test]
fn a_changed_or_foreign_blob_does_not_open() {
	let cipher = cipher();
	let mut sealed = cipher.seal(b"directory").unwrap();
	assert_eq!(BlobCipher::new([8; 32]).open(&sealed), Err(CipherError::Unauthentic));
	let last = sealed.len() - 1;
	sealed[last] ^= 1;
	assert_eq!(cipher.open(&sealed), Err(CipherError::Unauthentic));
	assert_eq!(cipher.open(&[0; 8]), Err(CipherError::Unauthentic), "shorter than a nonce");
}

#[test]
fn any_chunk_decrypts_alone_and_keeps_its_size() {
	let cipher = cipher();
	let content: Vec<u8> = (0..3 * CHUNK_SIZE).map(|index| (index % 251) as u8).collect();
	let key = cipher.new_content_key().unwrap();
	let mut encrypted = content.clone();
	key.apply(0, &mut encrypted);
	assert_ne!(encrypted, content);
	assert_eq!(encrypted.len(), content.len(), "chunks stay at the size the format expects");

	let reopened = cipher.content_key(&key.encryption_params()).unwrap();
	let mut third = encrypted[2 * CHUNK_SIZE..].to_vec();
	reopened.apply(2, &mut third);
	assert_eq!(
		third,
		content[2 * CHUNK_SIZE..],
		"a ranged read decrypts the chunk it asked for, from the manifest's parameters alone"
	);
}

#[test]
fn unknown_parameters_are_refused() {
	let cipher = cipher();
	assert!(matches!(cipher.content_key(&[]), Err(CipherError::UnknownParameters)));
	assert!(matches!(cipher.content_key(&[2; 25]), Err(CipherError::UnknownParameters)));
	assert!(matches!(cipher.content_key(&[1; 10]), Err(CipherError::UnknownParameters)));
}
