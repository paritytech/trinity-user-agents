//! Fixtures the tests of the chat room rules share.

// Frozen bytes that the Android host stores, from
// `ChatRoomDeclarationsScaleConformanceTest.kt`. Never change them.

/// A declared configuration in the first Android layout.
pub const ANDROID_CONFIG: &str = "01000100010810f09f918d10f09f94a5011841736b206d6501";
/// The default configuration in the first Android layout.
pub const ANDROID_CONFIG_DEFAULT: &str = "00000000000000";
/// A preview in the first Android layout, without `pinned` and `activity`.
pub const ANDROID_PREVIEW: &str = "010068e5cf8b010000010103000000000110f09f918d00000002000000";
/// A preview in the first Android layout with the never-written hidden badge.
pub const ANDROID_PREVIEW_HIDDEN: &str = "000100000000000000";
/// A pinned preview with an image badge and an activity.
pub const ANDROID_PREVIEW_PINNED: &str = "0001028468747470733a2f2f6578616d706c652e696e76616c69642f62616467652e706e6700000000000001013442656e20697320747970696e6701";

/// The bytes that `text` spells in hex.
///
/// # Panics
///
/// If `text` is not an even number of hex digits: a fixture is broken.
pub fn unhex(text: &str) -> Vec<u8> {
	(0..text.len())
		.step_by(2)
		.map(|index| u8::from_str_radix(&text[index..index + 2], 16).expect("fixture is hex"))
		.collect()
}

/// `bytes` in lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
	bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
