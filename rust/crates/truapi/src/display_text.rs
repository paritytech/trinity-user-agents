//! Text from outside the device, made safe to show a person.

/// `value` made safe to show a person, cut to `max_chars` characters, or `None`
/// when only spaces or nothing remains.
///
/// The characters [`is_display_unsafe`] names drop out, since they could
/// reorder the rest of a prompt that shows this value. The cap keeps a long
/// value from taking over that prompt.
pub fn sanitize_for_display(value: &str, max_chars: usize) -> Option<String> {
	let value = value
		.trim()
		.chars()
		.filter(|character| !is_display_unsafe(*character))
		.take(max_chars)
		.collect::<String>();
	(!value.trim().is_empty()).then_some(value)
}

/// Whether `character` must stay out of text a person reads.
///
/// True for control characters, bidi embeddings, overrides and isolates, the
/// Arabic letter mark, line and paragraph separators, the zero width space and
/// no-break space, and tag characters. They let two distinct values render
/// alike.
pub fn is_display_unsafe(character: char) -> bool {
	character.is_control() ||
		matches!(
			character,
			'\u{200b}'
				| '\u{061c}'
				| '\u{2028}' | '\u{2029}'   // line and paragraph separators
				| '\u{202a}'..='\u{202e}'
				| '\u{2066}'..='\u{2069}'
				| '\u{feff}'
				| '\u{e0000}'..='\u{e007f}'
		)
}
