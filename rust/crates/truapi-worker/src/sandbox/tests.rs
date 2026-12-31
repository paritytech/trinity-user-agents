use super::*;

/// A guest that was taken over chooses the length it passes and the bytes there. Bytes
/// that are not UTF-8 triple as text, so the host must not read a text as long as the
/// guest's memory.
#[test]
fn a_text_longer_than_the_host_reads_is_cut_before_it_is_decoded() {
	let whole_memory = vec![0xff; 4 << 20];

	let text = guest_text(&whole_memory);

	assert_eq!(text.len(), MAX_TEXT_READ_BYTES * char::REPLACEMENT_CHARACTER.len_utf8());
}
