//! Text from outside the device, made safe to show a person.

/// `value` made safe to show a person, or `None` when nothing visible remains.
///
/// The characters [`is_display_unsafe`] names drop out, since they could
/// reorder the rest of a prompt that shows this value. The result starts at the
/// first visible character and does not end in whitespace. It has at most
/// `max_chars` characters, so a long value cannot take over that prompt.
pub fn sanitize_for_display(value: &str, max_chars: usize) -> Option<String> {
	let shown: String = value
		.chars()
		.filter(|character| !is_display_unsafe(*character))
		.skip_while(|character| !is_visible(*character))
		.take(max_chars)
		.collect();
	let shown = shown.trim_end();
	(!shown.is_empty()).then(|| shown.to_owned())
}

/// Whether `character` shows anything by itself.
///
/// False for whitespace, the blank Braille pattern and the characters Unicode
/// calls default ignorable, such as joiners, variation selectors and Hangul
/// fillers. They stay after the first visible character, since emoji and
/// Persian text need some of them.
fn is_visible(character: char) -> bool {
	!character.is_whitespace() &&
		!matches!(
			character,
			'\u{00ad}'
				| '\u{034f}'
				| '\u{061c}'
				| '\u{115f}' | '\u{1160}'
				| '\u{17b4}' | '\u{17b5}'
				| '\u{180b}'..='\u{180f}'
				| '\u{200b}'..='\u{200f}'
				| '\u{202a}'..='\u{202e}'
				| '\u{2060}'..='\u{206f}'
				| '\u{2800}'               // the blank Braille pattern
				| '\u{3164}'
				| '\u{fe00}'..='\u{fe0f}'
				| '\u{feff}'
				| '\u{ffa0}'
				| '\u{fff0}'..='\u{fff8}'
				| '\u{1bca0}'..='\u{1bca3}'
				| '\u{1d173}'..='\u{1d17a}'
				| '\u{e0000}'..='\u{e0fff}'
		)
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
