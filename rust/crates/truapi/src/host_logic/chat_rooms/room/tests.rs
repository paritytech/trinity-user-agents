use super::{
	ChatHostRoomSupport, ChatRoomConfigDecision, ChatRoomDeleteDecision, ChatRoomFooterKind,
	ChatRoomFooterWrite, ChatRoomHistory, ChatRoomPolicy, chat_room_footer_write,
	chat_room_placeholder, chat_room_policy, decide_chat_room_config, decide_chat_room_delete,
};
use crate::{
	host_logic::chat_rooms::{ChatDeclarationsLayout, encode_chat_room_config},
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
			decide_chat_room_config(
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
		decide_chat_room_config(
			stored(config(true, true)),
			config(true, true),
			BOTH,
			ChatDeclarationsLayout::Wire
		),
		ChatRoomConfigDecision::Unchanged
	);
	// A room that declares nothing has the default configuration.
	assert_eq!(
		decide_chat_room_config(None, config(false, false), BOTH, ChatDeclarationsLayout::Wire),
		ChatRoomConfigDecision::Unchanged
	);
}

#[test]
fn a_change_of_product_source_discards_the_history_and_the_preview() {
	assert_eq!(
		decide_chat_room_config(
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
		decide_chat_room_config(
			stored(config(false, false)),
			config(false, true),
			BOTH,
			ChatDeclarationsLayout::Wire
		),
		ChatRoomConfigDecision::Store { config: vec![0, 1], discard_history: false }
	);
}

#[test]
fn a_delete_removes_only_a_room_the_product_hosts() {
	assert_eq!(decide_chat_room_delete(true), ChatRoomDeleteDecision::Delete);
	assert_eq!(decide_chat_room_delete(false), ChatRoomDeleteDecision::NothingToDelete);
}

#[test]
fn the_policy_follows_the_declarations_and_falls_back_to_the_defaults() {
	assert_eq!(
		chat_room_policy(None, None),
		ChatRoomPolicy { config: ChatRoomConfig::default(), shows_input: true }
	);
	assert_eq!(
		chat_room_policy(stored(config(true, false)), Some(ChatRoomFooterKind::Card)),
		ChatRoomPolicy { config: config(true, false), shows_input: false }
	);
	assert!(
		!chat_room_policy(None, Some(ChatRoomFooterKind::Empty)).shows_input,
		"an empty footer takes the place of the input"
	);
	assert!(
		chat_room_policy(Some(vec![9]), Some(ChatRoomFooterKind::TextInput)).shows_input,
		"a configuration that does not decode keeps the input of the default room"
	);
}

#[test]
fn the_text_input_footer_is_the_default_and_is_not_stored() {
	assert_eq!(chat_room_footer_write(ChatRoomFooterKind::TextInput), ChatRoomFooterWrite::Clear);
	assert_eq!(chat_room_footer_write(ChatRoomFooterKind::Empty), ChatRoomFooterWrite::Store);
	assert_eq!(chat_room_footer_write(ChatRoomFooterKind::Card), ChatRoomFooterWrite::Store);
}

#[test]
fn the_placeholder_shows_only_in_an_empty_room() {
	let declared = || Some("Say hi".to_owned());

	assert_eq!(chat_room_placeholder(declared(), ChatRoomHistory::Empty), declared());
	assert_eq!(chat_room_placeholder(declared(), ChatRoomHistory::HoldsMessages), None);
	assert_eq!(chat_room_placeholder(None, ChatRoomHistory::Empty), None);
}
