//! The ids under which a host stores the messages a product pushes.

/// The id under which a host stores a message that a product pushed to a
/// room.
///
/// A host gives each message one id across all its chats, but a product picks
/// the id of a message in one room only. So the host stores a pushed message
/// under `<chat_key>/<message_id>`, where `chat_key` is the host's own text
/// form of the id of the room's chat. A message the host made, such as a
/// message of the user, keeps the id the host gave it.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn chat_stored_message_id(chat_key: &str, message_id: &str) -> String {
	format!("{chat_key}/{message_id}")
}

/// The id under which the product knows a stored message.
///
/// It removes the prefix of [`chat_stored_message_id`]. An id without that
/// prefix is the id of a message the host made, which the product knows
/// under the same id.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn chat_product_message_id(chat_key: &str, stored_id: &str) -> String {
	stored_id
		.strip_prefix(chat_key)
		.and_then(|rest| rest.strip_prefix('/'))
		.unwrap_or(stored_id)
		.to_owned()
}

/// The stored ids that a product's message id can name in a room, the id of a
/// pushed message first.
///
/// A host looks them up in this order, among the messages of that room only,
/// and takes the first that it holds.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
pub fn chat_stored_message_candidates(chat_key: &str, message_id: &str) -> Vec<String> {
	vec![chat_stored_message_id(chat_key, message_id), message_id.to_owned()]
}

#[cfg(test)]
mod tests;
