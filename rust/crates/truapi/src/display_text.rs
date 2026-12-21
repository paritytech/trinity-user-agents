//! Text from outside the device, made safe to show a person.

/// `value` made safe to render, cut to `max_chars` characters, or `None`
/// when only spaces or nothing remains.
///
/// Control characters, line breaks and the bidirectional overrides drop out,
/// because a prompt that concatenates this value with its own text is
/// otherwise a surface for reordering what the user reads. The cap bounds what
/// an unbounded field can push into that prompt.
pub fn sanitize_for_display(value: &str, max_chars: usize) -> Option<String> {
	let value = value
		.trim()
		.chars()
		.filter(|character| {
			!character.is_control() &&
				!matches!(
					character,
					'\u{061c}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
				)
		})
		.take(max_chars)
		.collect::<String>();
	(!value.trim().is_empty()).then_some(value)
}
