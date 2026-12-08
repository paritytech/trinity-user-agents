//! The subject of an Honour vote and its id on chain.

use sp_crypto_hashing::blake2_256;
use truapi::latest::HonourSubject;

const DOTNS_PREFIX: &[u8] = b"honour/subject/dotns:";
const TAG_PREFIX: &[u8] = b"honour/subject/tag:";
const ITEM_PREFIX: &[u8] = b"honour/subject/item:";
const MAX_LEN: usize = 128;

/// The id the chain keys `subject`'s scores by, the `blake2_256` of
/// `"honour/subject/dotns:" ++ name`, `"honour/subject/tag:" ++ tag` or
/// `"honour/subject/item:" ++ scope ++ "/" ++ id`, with names in the form
/// [`crate::ProductId`] normalizes them to. `None` for a subject the host
/// rejects with `InvalidSubject`.
pub fn subject_id(subject: &HonourSubject) -> Option<[u8; 32]> {
	let preimage = match subject {
		HonourSubject::DotNs(name) => {
			if name.is_localhost() {
				return None;
			}
			[DOTNS_PREFIX, name.as_str().as_bytes()].concat()
		},
		HonourSubject::Tag(tag) => {
			if !is_valid_text(tag, |byte| byte == b'-' || byte == b'_') {
				return None;
			}
			[TAG_PREFIX, tag.as_bytes()].concat()
		},
		HonourSubject::Item { scope, id } => {
			if scope.is_localhost() || !is_valid_text(id, |byte| b"-._/".contains(&byte)) {
				return None;
			}
			[ITEM_PREFIX, scope.as_str().as_bytes(), b"/", id.as_bytes()].concat()
		},
	};
	Some(blake2_256(&preimage))
}

/// Whether `text` is 1 to [`MAX_LEN`] bytes of `a-z`, `0-9` and the bytes
/// `is_symbol` accepts.
fn is_valid_text(text: &str, is_symbol: impl Fn(u8) -> bool) -> bool {
	(1..=MAX_LEN).contains(&text.len()) &&
		text.bytes()
			.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || is_symbol(byte))
}

#[cfg(test)]
mod tests;
