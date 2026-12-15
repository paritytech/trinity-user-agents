use super::{ChatHostRoomSupport, ChatRoomConfigDecision, chat_room_config_decision};
use crate::{
	host_logic::chat_rooms::{ChatDeclarationsLayout, declarations::encode_chat_room_config},
	latest::ChatRoomConfig,
};

const BOTH: ChatHostRoomSupport =
	ChatHostRoomSupport { product_source: true, reaction_details: true };
const HOST_STORED_ONLY: ChatHostRoomSupport =
	ChatHostRoomSupport { product_source: false, reaction_details: true };

fn config(product_source: bool, reaction_details: bool) -> ChatRoomConfig {
	ChatRoomConfig { product_source, reaction_details }
}

fn stored(config: ChatRoomConfig) -> Option<Vec<u8>> {
	Some(encode_chat_room_config(config, ChatDeclarationsLayout::Wire))
}

#[test]
fn a_config_the_host_cannot_keep_is_refused_before_anything_changes() {
	for current in [None, stored(config(false, false))] {
		assert_eq!(
			chat_room_config_decision(
				current,
				config(true, false),
				HOST_STORED_ONLY,
				ChatDeclarationsLayout::Wire
			),
			ChatRoomConfigDecision::Unsupported
		);
	}
}

#[test]
fn the_same_config_changes_nothing() {
	assert_eq!(
		chat_room_config_decision(
			stored(config(true, true)),
			config(true, true),
			BOTH,
			ChatDeclarationsLayout::Wire
		),
		ChatRoomConfigDecision::Unchanged
	);
	// A room that declares nothing, or whose stored bytes do not decode, has
	// the default configuration.
	for current in [None, Some(vec![9])] {
		assert_eq!(
			chat_room_config_decision(
				current,
				config(false, false),
				BOTH,
				ChatDeclarationsLayout::Wire
			),
			ChatRoomConfigDecision::Unchanged
		);
	}
}

#[test]
fn a_change_of_product_source_discards_the_history_and_the_preview() {
	assert_eq!(
		chat_room_config_decision(
			None,
			config(true, false),
			BOTH,
			ChatDeclarationsLayout::AndroidRoom
		),
		ChatRoomConfigDecision::Store {
			config: encode_chat_room_config(
				config(true, false),
				ChatDeclarationsLayout::AndroidRoom
			),
			discard_history: true,
		}
	);
}

#[test]
fn a_change_of_reaction_details_alone_keeps_the_history() {
	assert_eq!(
		chat_room_config_decision(
			stored(config(false, false)),
			config(false, true),
			BOTH,
			ChatDeclarationsLayout::Wire
		),
		ChatRoomConfigDecision::Store { config: vec![0, 1], discard_history: false }
	);
}
