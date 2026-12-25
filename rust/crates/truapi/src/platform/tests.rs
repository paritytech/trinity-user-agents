use super::*;

#[test]
fn hop_dialing_requires_exact_secure_endpoint_membership() {
	let allowed = vec!["wss://hop.example/rpc".to_string()];
	assert!(ensure_allowed_hop_endpoint(&allowed[0], &allowed).is_ok());
	for endpoint in [
		"wss://hop.example/rpc/",
		"wss://HOP.example/rpc",
		"wss://hop.example:443/rpc",
		"wss://hop.example/rpc?other=1",
		"wss://hop.example.evil/rpc",
	] {
		assert!(ensure_allowed_hop_endpoint(endpoint, &allowed).is_err());
	}
	// Even malformed trusted configuration must not weaken the dial policy.
	for endpoint in [
		"ws://hop.example/rpc",
		"https://hop.example/rpc",
		"wss://user:secret@hop.example/rpc",
		"wss://@hop.example/rpc",
		"wss://hop.example\\rpc",
		"wss://hop.example/rpc#fragment",
		"wss://hop.example/\nrpc",
		" wss://hop.example/rpc",
	] {
		assert!(ensure_allowed_hop_endpoint(endpoint, &[endpoint.to_string()]).is_err());
	}
}

fn file_with_url(url: &str) -> ChatMessageContent {
	ChatMessageContent::File(ChatFile {
		url: url.to_string(),
		file_name: "report.pdf".to_string(),
		mime_type: "application/pdf".to_string(),
		size_bytes: 1,
		text: None,
	})
}

#[test]
fn a_message_url_is_screened_like_an_icon() {
	// The icon field already rejects these. A file card is fetched or
	// opened the same way, so the same allowlist applies.
	for hostile in [
		"javascript:alert(document.cookie)",
		"file:///etc/passwd",
		"content://com.host.provider/secret",
		"data:image/svg+xml,<svg onload=alert(1)>",
	] {
		assert_eq!(
			validate_chat_message_content(file_with_url(hostile)),
			Err(ChatFieldError::RejectedScheme { field: "url" }),
			"{hostile} must be rejected"
		);
	}

	// Characters a URL parser drops are rejected before it runs, so the
	// string a host renders is the string the scheme check ran against.
	for smuggled in [
		"java\tscript:alert(1)",
		"\u{0}javascript:alert(1)",
		"https:/\t/evil.invalid/x",
		"https://\u{200b}evil.invalid/x",
		"https://example.invalid/\u{202e}gpj.exe",
	] {
		assert_eq!(
			validate_chat_message_content(file_with_url(smuggled)),
			Err(ChatFieldError::UnsafeCharacter { field: "url" }),
			"{smuggled} must be rejected"
		);
	}

	// What reaches the host is what the parser resolved.
	assert_eq!(
		validate_chat_message_content(file_with_url("https://example.invalid")),
		Ok(file_with_url("https://example.invalid/"))
	);
}

#[test]
fn a_file_name_cannot_reverse_its_own_extension() {
	// A bidi override renders `invoice<RLO>gnp.exe` as `invoiceexe.png`
	// on the download affordance the host draws.
	let spoofed = ChatMessageContent::File(ChatFile {
		url: "https://example.invalid/f".to_string(),
		file_name: "invoice\u{202e}gnp.exe".to_string(),
		mime_type: "application/pdf".to_string(),
		size_bytes: 1,
		text: None,
	});
	assert_eq!(
		validate_chat_message_content(spoofed),
		Err(ChatFieldError::UnsafeCharacter { field: "fileName" })
	);
}

#[test]
fn message_content_is_bounded_by_count_and_by_bytes() {
	let too_many = ChatMessageContent::Actions(ChatActions {
		text: None,
		actions: (0..CHAT_ACTIONS_MAX + 1)
			.map(|index| ChatAction { action_id: format!("a{index}"), title: "go".to_string() })
			.collect(),
		layout: truapi::latest::ChatActionLayout::Column,
	});
	assert_eq!(
		validate_chat_message_content(too_many),
		Err(ChatFieldError::TooMany { field: "actions", limit: CHAT_ACTIONS_MAX })
	);

	let too_long = ChatMessageContent::Text { text: "x".repeat(CHAT_BODY_MAX_BYTES + 1) };
	assert_eq!(
		validate_chat_message_content(too_long),
		Err(ChatFieldError::TooLong { field: "text", limit: CHAT_BODY_MAX_BYTES })
	);

	let too_much_media = ChatMessageContent::RichText(ChatRichText {
		text: None,
		media: (0..CHAT_MEDIA_MAX + 1)
			.map(|_| ChatMedia { url: "https://example.invalid/m".to_string() })
			.collect(),
	});
	assert_eq!(
		validate_chat_message_content(too_much_media),
		Err(ChatFieldError::TooMany { field: "media", limit: CHAT_MEDIA_MAX })
	);
}

#[test]
fn a_message_body_carries_the_text_a_person_typed() {
	// A chat message is written text: line breaks and tabs are content,
	// and the bytes must survive so a product can echo-compare them.
	let markdown = "# Report\n\n| a | b |\n| - | - |\n\tindented\n";
	assert_eq!(
		validate_chat_message_content(ChatMessageContent::Text { text: markdown.to_string() }),
		Ok(ChatMessageContent::Text { text: markdown.to_string() })
	);

	// Neither trimmed nor NFC-normalized.
	let unnormalized = "  cafe\u{301}  ";
	assert_eq!(
		validate_chat_message_content(ChatMessageContent::Text { text: unnormalized.to_string() }),
		Ok(ChatMessageContent::Text { text: unnormalized.to_string() })
	);

	// The bidi screen still applies.
	assert_eq!(
		validate_chat_message_content(ChatMessageContent::Text {
			text: "pay \u{202e}yletamitigel".to_string(),
		}),
		Err(ChatFieldError::UnsafeCharacter { field: "text" })
	);
}

/// Thai and Khmer text marks word breaks with U+200B, and a subdivision flag
/// is a run of tag characters. Both are text a person writes, so a message
/// carries them byte for byte, in each version's message text.
#[test]
fn a_message_body_keeps_word_breaks_and_subdivision_flags() {
	let scotland = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
	for text in ["สวัสดี\u{200b}ครับ".to_string(), format!("Go team {scotland}!")]
	{
		assert_eq!(
			validate_chat_message_content(ChatMessageContent::Text { text: text.clone() }),
			Ok(ChatMessageContent::Text { text: text.clone() }),
			"{text:?}"
		);
		let body = ChatMessageBody::Text { text: text.clone() };
		assert_eq!(validate_chat_message_body(body.clone(), &[]), Ok(body), "{text:?}");
		let caption = ChatMessageBody::RichText { text: Some(text.clone()), media: Vec::new() };
		assert_eq!(validate_chat_message_body(caption.clone(), &[]), Ok(caption), "{text:?}");
	}
}

/// The body allows only those characters. The bidi controls, the other
/// invisible format characters and control characters stay refused, and a
/// name or an id still refuses the word break and the tag characters.
#[test]
fn a_message_body_keeps_refusing_the_other_unsafe_characters() {
	let refused =
		['\u{061c}', '\u{202a}', '\u{2066}', '\u{2028}', '\u{feff}', '\u{7}', '\u{e0001}'];
	for refused in refused {
		let text = format!("see{refused}you");
		assert_eq!(
			validate_chat_message_body(ChatMessageBody::Text { text: text.clone() }, &[]),
			Err(ChatFieldError::UnsafeCharacter { field: "text" }),
			"{text:?}"
		);
	}
	for kept_out_of_labels in ["see\u{200b}you", "team\u{e0067}"] {
		assert_eq!(
			validate_chat_name("name", kept_out_of_labels),
			Err(ChatFieldError::UnsafeCharacter { field: "name" }),
			"{kept_out_of_labels:?}"
		);
		assert_eq!(
			normalize_chat_identifier("messageId", kept_out_of_labels),
			Err(ChatFieldError::UnsafeCharacter { field: "messageId" }),
			"{kept_out_of_labels:?}"
		);
	}
}

#[test]
fn a_reaction_keeps_the_emoji_a_person_picked() {
	// Subdivision flags encode as tag characters, which a display label
	// rejects and a picked glyph must not.
	for emoji in [
		"\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}",
		"\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
		"\u{2764}\u{fe0f}",
		"\u{1f1ee}\u{1f1f3}",
	] {
		assert_eq!(
			validate_chat_message_content(ChatMessageContent::Reaction(ChatReaction {
				message_id: "message-1".to_string(),
				emoji: emoji.to_string(),
			})),
			Ok(ChatMessageContent::Reaction(ChatReaction {
				message_id: "message-1".to_string(),
				emoji: emoji.to_string(),
			})),
			"{emoji:?} must survive"
		);
	}
}

fn placed(emoji: &str) -> ChatFeedUpdate {
	ChatFeedUpdate::ReactionPlaced {
		message_id: "m1".to_string(),
		participant_id: "contact".to_string(),
		emoji: emoji.to_string(),
	}
}

/// A v2 reaction is one emoji of the Unicode emoji data, in any of its
/// sequence forms, and reaches the host in its fully qualified spelling, so a
/// host that matches reactions by their text finds both spellings of one emoji.
#[test]
fn a_v2_reaction_is_one_emoji_in_its_fully_qualified_spelling() {
	let heart = "\u{2764}\u{fe0f}";
	let scotland = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
	let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
	for (sent, received) in [
		("\u{2764}", heart),
		(heart, heart),
		("\u{1f44d}", "\u{1f44d}"),
		("\u{1f44d}\u{1f3fd}", "\u{1f44d}\u{1f3fd}"),
		(family, family),
		(scotland, scotland),
		("\u{1f1ee}\u{1f1f3}", "\u{1f1ee}\u{1f1f3}"),
		("1\u{20e3}", "1\u{fe0f}\u{20e3}"),
		(" \u{1f44d} ", "\u{1f44d}"),
	] {
		assert_eq!(validate_chat_feed_update(placed(sent), &[]), Ok(placed(received)), "{sent:?}");
	}
}

/// Text, a run of emoji, a part of a sequence or a text-style spelling names
/// no one emoji, so it is not a reaction.
#[test]
fn a_v2_reaction_that_is_not_one_emoji_is_refused() {
	for sent in [
		"lol",
		"1",
		"#",
		"",
		"\u{1f44d}\u{1f44d}",
		"\u{2764}\u{fe0e}",
		"\u{1f3fd}",
		"\u{1f1ee}",
		"\u{1f44d}\u{202e}",
	] {
		assert_eq!(
			validate_chat_feed_update(placed(sent), &[]),
			Err(ChatFieldError::NotAnEmoji { field: "emoji" }),
			"{sent:?}"
		);
	}
	assert_eq!(
		validate_chat_feed_update(placed(&"x".repeat(CHAT_FIELD_MAX_BYTES + 1)), &[]),
		Err(ChatFieldError::TooLong { field: "emoji", limit: CHAT_FIELD_MAX_BYTES })
	);
}

/// Each summary of a message names a different emoji. Two spellings of one
/// emoji are the same emoji, and a skin tone makes another one.
#[test]
fn a_message_counts_each_emoji_once_in_any_spelling() {
	let summary = |emoji: &str| ChatReactionSummary {
		emoji: emoji.to_string(),
		count: 1,
		reacted_by_user: false,
		unseen: false,
	};
	let with = |emojis: [&str; 2]| ChatMessage {
		reactions: emojis.map(summary).to_vec(),
		..text_message("m1")
	};

	assert_eq!(
		validate_chat_message(with(["\u{2764}", "\u{2764}\u{fe0f}"]), &[]),
		Err(ChatFieldError::Duplicate { field: "emoji" })
	);
	assert_eq!(
		validate_chat_message(with(["\u{1f44d}", "\u{1f44d}\u{1f3fd}"]), &[]),
		Ok(with(["\u{1f44d}", "\u{1f44d}\u{1f3fd}"]))
	);
}

/// The reaction a preview shows follows the same rule.
#[test]
fn a_preview_reaction_is_one_emoji_in_its_fully_qualified_spelling() {
	let preview = |emoji: &str| ChatRoomPreview {
		timestamp: None,
		badge: None,
		last_message: None,
		last_reaction: Some(ChatPreviewReaction {
			emoji: emoji.to_string(),
			by_user: false,
			message: None,
			removed: false,
		}),
		unseen_reactions: 1,
		pinned: false,
		activity: None,
	};

	assert_eq!(
		validate_chat_room_preview(preview("\u{2764}"), &[]),
		Ok(preview("\u{2764}\u{fe0f}"))
	);
	assert_eq!(
		validate_chat_room_preview(preview("lol"), &[]),
		Err(ChatFieldError::NotAnEmoji { field: "emoji" })
	);
}

/// A reaction that `post_message` carries keeps the rules it shipped with:
/// any short text without control or bidi characters, as the product wrote it.
#[test]
fn a_posted_reaction_keeps_the_rules_it_shipped_with() {
	for emoji in ["lol", "\u{2764}"] {
		let reaction = ChatMessageContent::Reaction(ChatReaction {
			message_id: "message-1".to_string(),
			emoji: emoji.to_string(),
		});
		assert_eq!(validate_chat_message_content(reaction.clone()), Ok(reaction), "{emoji:?}");
	}
}

#[test]
fn every_screened_field_rejects_its_own_hostile_value() {
	// One case per screen, so removing any single one fails a test.
	let media = ChatMessageContent::RichText(ChatRichText {
		text: None,
		media: vec![ChatMedia { url: "javascript:alert(1)".to_string() }],
	});
	assert_eq!(
		validate_chat_message_content(media),
		Err(ChatFieldError::RejectedScheme { field: "url" })
	);

	let action = ChatMessageContent::Actions(ChatActions {
		text: None,
		actions: vec![ChatAction {
			action_id: "app\u{200d}rove".to_string(),
			title: "Approve".to_string(),
		}],
		layout: truapi::latest::ChatActionLayout::Column,
	});
	assert_eq!(
		validate_chat_message_content(action),
		Err(ChatFieldError::UnsafeCharacter { field: "actionId" })
	);

	let mime = ChatMessageContent::File(ChatFile {
		url: "https://example.invalid/f".to_string(),
		file_name: "f".to_string(),
		mime_type: "text/\u{202e}nialp".to_string(),
		size_bytes: 1,
		text: None,
	});
	assert_eq!(
		validate_chat_message_content(mime),
		Err(ChatFieldError::UnsafeCharacter { field: "mimeType" })
	);

	let custom_type = ChatMessageContent::Custom(ChatCustomMessage {
		message_type: "  ".to_string(),
		payload: Vec::new(),
	});
	assert_eq!(
		validate_chat_message_content(custom_type),
		Err(ChatFieldError::Empty { field: "messageType" })
	);

	let payload = ChatMessageContent::Custom(ChatCustomMessage {
		message_type: "vote".to_string(),
		payload: vec![0; CHAT_CUSTOM_PAYLOAD_MAX_BYTES + 1],
	});
	assert_eq!(
		validate_chat_message_content(payload),
		Err(ChatFieldError::TooLong { field: "payload", limit: CHAT_CUSTOM_PAYLOAD_MAX_BYTES })
	);

	let emoji = ChatMessageContent::Reaction(ChatReaction {
		message_id: "message-1".to_string(),
		emoji: "\u{202e}".to_string(),
	});
	assert_eq!(
		validate_chat_message_content(emoji),
		Err(ChatFieldError::UnsafeCharacter { field: "emoji" })
	);

	// The removal variant screens the same fields as the addition.
	let removed = ChatMessageContent::ReactionRemoved(ChatReaction {
		message_id: "  ".to_string(),
		emoji: "\u{1f3b2}".to_string(),
	});
	assert_eq!(
		validate_chat_message_content(removed),
		Err(ChatFieldError::Empty { field: "messageId" })
	);

	// Every optional body, not just the one `Text` carries.
	let bidi = "pay \u{202e}yletamitigel".to_string();
	let bodies = [
		ChatMessageContent::RichText(ChatRichText { text: Some(bidi.clone()), media: Vec::new() }),
		ChatMessageContent::Actions(ChatActions {
			text: Some(bidi.clone()),
			actions: Vec::new(),
			layout: truapi::latest::ChatActionLayout::Column,
		}),
		ChatMessageContent::File(ChatFile {
			url: "https://example.invalid/f".to_string(),
			file_name: "f".to_string(),
			mime_type: "text/plain".to_string(),
			size_bytes: 1,
			text: Some(bidi),
		}),
	];
	for body in bodies {
		assert_eq!(
			validate_chat_message_content(body.clone()),
			Err(ChatFieldError::UnsafeCharacter { field: "text" }),
			"{body:?} must screen its body"
		);
	}

	let title = ChatMessageContent::Actions(ChatActions {
		text: None,
		actions: vec![ChatAction {
			action_id: "approve".to_string(),
			title: "Approve\u{202e}".to_string(),
		}],
		layout: truapi::latest::ChatActionLayout::Column,
	});
	assert_eq!(
		validate_chat_message_content(title),
		Err(ChatFieldError::UnsafeCharacter { field: "title" })
	);
}

#[test]
fn an_icon_is_screened_and_resolved_like_a_message_url() {
	// `validate_chat_icon` shares the url path's screen and resolution, and
	// is reached from `create_room` and `register_bot` rather than here.
	assert_eq!(
		validate_chat_icon("icon", "https://example.invalid/\u{202e}gpj.exe"),
		Err(ChatFieldError::UnsafeCharacter { field: "icon" })
	);
	assert_eq!(
		validate_chat_icon("icon", "https://example.invalid").unwrap(),
		"https://example.invalid/"
	);
	assert_eq!(validate_chat_icon("icon", "  ").unwrap(), "");
}

#[test]
fn a_name_cannot_break_its_own_line() {
	// U+2028 and U+2029 are Zl/Zp, not Cc, so `char::is_control` misses
	// them -- yet they break a line exactly like the `\n` this rejects,
	// which is what hides an extension on a one-line download affordance.
	for separator in ['\u{2028}', '\u{2029}'] {
		let spoofed = ChatMessageContent::File(ChatFile {
			url: "https://example.invalid/f".to_string(),
			file_name: format!("invoice.pdf{separator}        .exe"),
			mime_type: "application/pdf".to_string(),
			size_bytes: 1,
			text: None,
		});
		assert_eq!(
			validate_chat_message_content(spoofed),
			Err(ChatFieldError::UnsafeCharacter { field: "fileName" }),
			"{separator:?} must be rejected in a name"
		);
	}
}

#[test]
fn a_url_budget_applies_to_what_the_host_receives() {
	// Resolution percent-encodes, so a URL measured on arrival can land
	// nearly three times over budget.
	// Each of these is 3 bytes raw and 9 percent-encoded, so the arriving
	// string fits the budget and the resolved one does not.
	let padded = format!("https://example.invalid/{}", "\u{4e00}".repeat(300));
	assert!(padded.len() <= CHAT_URL_MAX_BYTES);
	assert_eq!(
		validate_chat_message_content(file_with_url(&padded)),
		Err(ChatFieldError::TooLong { field: "url", limit: CHAT_URL_MAX_BYTES })
	);
}

#[test]
fn action_ids_that_normalize_alike_are_rejected() {
	// Normalization maps these onto one key. Accepting both would give the
	// user two buttons whose trigger the product cannot tell apart.
	let colliding = ChatMessageContent::Actions(ChatActions {
		text: None,
		actions: vec![
			ChatAction { action_id: "approve".to_string(), title: "Approve".to_string() },
			ChatAction { action_id: " approve ".to_string(), title: "Reject".to_string() },
		],
		layout: truapi::latest::ChatActionLayout::Column,
	});
	assert_eq!(
		validate_chat_message_content(colliding),
		Err(ChatFieldError::Duplicate { field: "actionId" })
	);

	// A literal repeat is the same defect without the normalization step.
	let repeated = ChatMessageContent::Actions(ChatActions {
		text: None,
		actions: vec![
			ChatAction { action_id: "approve".to_string(), title: "Approve".to_string() },
			ChatAction { action_id: "approve".to_string(), title: "Reject".to_string() },
		],
		layout: truapi::latest::ChatActionLayout::Column,
	});
	assert_eq!(
		validate_chat_message_content(repeated),
		Err(ChatFieldError::Duplicate { field: "actionId" })
	);
}

#[test]
fn a_file_name_cannot_address_a_path() {
	// A host joining this onto a cache directory must not be handed a
	// separator or a parent reference.
	for traversal in [
		"../../../../data/data/io.parity.wallet/files/session.json",
		"..",
		"a/b.txt",
		"a\\b.txt",
		"C:evil.exe",
	] {
		assert_eq!(
			validate_chat_message_content(ChatMessageContent::File(ChatFile {
				url: "https://example.invalid/f".to_string(),
				file_name: traversal.to_string(),
				mime_type: "application/pdf".to_string(),
				size_bytes: 1,
				text: None,
			})),
			Err(ChatFieldError::PathComponent { field: "fileName" }),
			"{traversal:?} must be rejected"
		);
	}
}

#[test]
fn a_url_budget_is_measured_after_resolution_on_every_field() {
	// Percent-encoding grows a non-ASCII path threefold, so a value that
	// arrives inside its cap can leave well past it. Measuring the arriving
	// string alone let an icon through at three times its budget.
	let long_path = "\u{00e9}".repeat(CHAT_ICON_MAX_BYTES / 4);
	let icon = format!("https://icons.invalid/{long_path}");
	assert!(icon.len() <= CHAT_ICON_MAX_BYTES, "arrives inside its cap");
	assert!(
		Url::parse(&icon).expect("a parsable https url").to_string().len() > CHAT_ICON_MAX_BYTES,
		"resolves past it"
	);

	assert_eq!(
		validate_chat_icon("icon", &icon),
		Err(ChatFieldError::TooLong { field: "icon", limit: CHAT_ICON_MAX_BYTES })
	);

	let message_url =
		format!("https://files.invalid/{}", "\u{00e9}".repeat(CHAT_URL_MAX_BYTES / 4));
	assert!(message_url.len() <= CHAT_URL_MAX_BYTES);
	assert_eq!(
		validate_chat_url("url", &message_url),
		Err(ChatFieldError::TooLong { field: "url", limit: CHAT_URL_MAX_BYTES })
	);
}

#[test]
fn a_url_must_not_carry_credentials() {
	// `Url::to_string` keeps `user:pass@`, so a host handed this would
	// fetch with the credentials and log them.
	for field_url in
		["https://user:pass@example.invalid/avatar.png", "https://user@example.invalid/avatar.png"]
	{
		assert_eq!(
			validate_chat_icon("icon", field_url),
			Err(ChatFieldError::Credentials { field: "icon" }),
			"{field_url:?} must be rejected"
		);
		assert_eq!(
			validate_chat_url("url", field_url),
			Err(ChatFieldError::Credentials { field: "url" }),
			"{field_url:?} must be rejected"
		);
	}
}

#[test]
fn reachability_is_the_hosts_decision_and_the_docs_say_so() {
	// Named rather than incidental: the trait doc tells a host these pass
	// and that fetching them is its own call. A core that guessed would
	// break a host serving its own media from localhost, so if this ever
	// starts rejecting, the doc has to change with it.
	for reachable_only_by_the_host in [
		"https://127.0.0.1:9944/rpc",
		"https://[::1]/admin",
		"https://169.254.169.254/latest/meta-data/",
		"https://10.0.0.1/internal",
	] {
		assert!(
			validate_chat_url("url", reachable_only_by_the_host).is_ok(),
			"{reachable_only_by_the_host:?} is the host's call, not the core's"
		);
	}
}

#[test]
fn the_published_limits_are_the_enforced_limits() {
	// `Chat::post_message`'s doc states these numbers to products in prose,
	// so a test asserting `CONST + 1` would let the constant drift away
	// from the contract without failing.
	assert_eq!(CHAT_BODY_MAX_BYTES, 16 * 1024);
	assert_eq!(CHAT_URL_MAX_BYTES, 2048);
	assert_eq!(CHAT_ACTIONS_MAX, 32);
	assert_eq!(CHAT_MEDIA_MAX, 32);
	assert_eq!(CHAT_CUSTOM_PAYLOAD_MAX_BYTES, 256 * 1024);
	assert_eq!(CHAT_FIELD_MAX_BYTES, 256);
}

#[test]
fn a_reaction_names_its_message_as_an_identifier() {
	// `message_id` addresses a message the way `room_id` addresses a room,
	// so it gets the identifier screen rather than the display one.
	let confusable = ChatMessageContent::Reaction(ChatReaction {
		message_id: "message\u{200d}-1".to_string(),
		emoji: "\u{1f3b2}".to_string(),
	});
	assert_eq!(
		validate_chat_message_content(confusable),
		Err(ChatFieldError::UnsafeCharacter { field: "messageId" })
	);

	let blank = ChatMessageContent::Reaction(ChatReaction {
		message_id: "   ".to_string(),
		emoji: "\u{1f3b2}".to_string(),
	});
	assert_eq!(
		validate_chat_message_content(blank),
		Err(ChatFieldError::Empty { field: "messageId" })
	);
}

#[test]
fn auth_session_storage_key_has_stable_encoding() {
	assert_eq!(CoreStorageKey::AuthSession.encode(), [0]);
}

#[test]
fn sso_responder_request_ledger_key_has_stable_encoding() {
	let key = CoreStorageKey::SsoResponderRequestLedger {
		root_public_key: [0x11; 32],
		peer_statement_account_id: [0x22; 32],
		peer_encryption_public_key: [0x33; 32],
	};
	let mut expected = vec![11];
	expected.extend([0x11; 32]);
	expected.extend([0x22; 32]);
	expected.extend([0x33; 32]);

	assert_eq!(key.encode(), expected);
}

#[test]
fn product_context_encoding_matches_the_generated_host_codec() {
	// The generated TS host codec is
	// `S.Struct({productId: S.str, executionKind: S.Status("App", "Widget", "Worker")})`,
	// so the field order and the variant indices below are the wire
	// contract every JS host decodes against. The JS half of this pair is
	// `product context encoding matches the Rust platform codec` in
	// `js/packages/truapi-host/src/host-callbacks-adapter.test.ts`, which
	// asserts the same bytes through that generated codec.
	assert_eq!(ExecutableKind::App.encode(), [0]);
	assert_eq!(ExecutableKind::Widget.encode(), [1]);
	assert_eq!(ExecutableKind::Worker.encode(), [2]);

	let context =
		ProductContext::new_with_execution(ProductId::for_test("app.dot"), ExecutableKind::Worker);
	assert_eq!(context.encode(), [28, b'a', b'p', b'p', b'.', b'd', b'o', b't', 2]);
	assert_eq!(ProductContext::decode(&mut context.encode().as_slice()), Ok(context));
}

#[test]
fn product_context_decoding_rejects_ids_the_constructor_rejects() {
	// Hand-built frames, not values this crate can encode: `Decode` must
	// apply the same product-id policy as the constructor so decoding
	// cannot mint a context with an unscoped or empty product id.
	for product_id in ["evil", "", "  "] {
		let frame = (product_id.to_string(), ExecutableKind::App).encode();
		assert!(
			ProductContext::decode(&mut frame.as_slice()).is_err(),
			"{product_id:?} must not decode into a ProductContext"
		);
	}
}

#[test]
fn product_context_decoding_normalizes_the_product_id() {
	// Derivation and product-scoped storage are keyed by `product_id`, so
	// a non-canonical id off the wire has to land in the same scope the
	// constructor would produce rather than opening a second one.
	let frame = ("App.DOT".to_string(), ExecutableKind::App).encode();
	let decoded = ProductContext::decode(&mut frame.as_slice()).expect("product id normalizes");
	assert_eq!(decoded.product_id.as_str(), "app.dot");
	assert_eq!(decoded, ProductContext::new(ProductId::for_test("app.dot")));
}

#[test]
fn core_storage_key_description_is_strict_and_product_scoped() {
	let permission = CoreStorageKey::device_permission_authorization(
		&ProductId::for_test("product.dot"),
		&HostDevicePermissionRequest::Camera,
	)
	.encode();
	assert_eq!(
		describe_core_storage_key(&permission),
		Ok(CoreStorageKeyDescription {
			kind: "PermissionAuthorization".to_string(),
			owner: Some(CoreStorageKeyOwner::Product(ProductId::for_test("product.dot"))),
			permission_request: Some(PermissionAuthorizationRequest::Device(
				HostDevicePermissionRequest::Camera
			)),
		})
	);
	for (key, kind, owner) in [
		(CoreStorageKey::AuthSession, "AuthSession", None),
		(CoreStorageKey::PairingDeviceIdentity, "PairingDeviceIdentity", None),
		(
			CoreStorageKey::AllowanceKeys { session_id: "session".to_string() },
			"AllowanceKeys",
			None,
		),
		(CoreStorageKey::LastProcessedPairingStatement, "LastProcessedPairingStatement", None),
		(
			CoreStorageKey::AutoSigningKey { product_id: ProductId::for_test("product.dot") },
			"AutoSigningKey",
			Some(CoreStorageKeyOwner::Product(ProductId::for_test("product.dot"))),
		),
		(CoreStorageKey::AutoSigningKeys, "AutoSigningKeys", None),
		(CoreStorageKey::RingVrfRegistry { root_public_key: [0x42; 32] }, "RingVrfRegistry", None),
		(CoreStorageKey::StatementRenewalTargets, "StatementRenewalTargets", None),
		(CoreStorageKey::DeviceEncryptionKey, "DeviceEncryptionKey", None),
		(
			CoreStorageKey::SsoResponderRequestLedger {
				root_public_key: [0x11; 32],
				peer_statement_account_id: [0x22; 32],
				peer_encryption_public_key: [0x33; 32],
			},
			"SsoResponderRequestLedger",
			None,
		),
		(
			CoreStorageKey::WorkerManifest { product_label: "ramp".to_string() },
			"WorkerManifest",
			Some(CoreStorageKeyOwner::ProductLabel("ramp".to_string())),
		),
		(CoreStorageKey::FundingSupport, "FundingSupport", None),
		(CoreStorageKey::StackRecord { stack_id: "stack".to_string() }, "StackRecord", None),
		(CoreStorageKey::SessionTimes, "SessionTimes", None),
		(CoreStorageKey::PendingSessionRotation, "PendingSessionRotation", None),
		(CoreStorageKey::UndeliveredGrants, "UndeliveredGrants", None),
		(CoreStorageKey::UnscopedProductStorageOwner, "UnscopedProductStorageOwner", None),
		(CoreStorageKey::RemoteConfigOverrides, "RemoteConfigOverrides", None),
		(
			CoreStorageKey::AppManifest { product_label: "ramp".to_string() },
			"AppManifest",
			Some(CoreStorageKeyOwner::ProductLabel("ramp".to_string())),
		),
	] {
		let description = describe_core_storage_key(&key.encode()).expect("valid key");
		assert_eq!(
			description,
			CoreStorageKeyDescription { kind: kind.to_string(), owner, permission_request: None }
		);
	}

	assert_eq!(
		describe_core_storage_key(&[]),
		Err(CoreStorageKeyDescriptionError::InvalidEncoding)
	);
	let mut trailing = CoreStorageKey::AuthSession.encode();
	trailing.push(0);
	assert_eq!(
		describe_core_storage_key(&trailing),
		Err(CoreStorageKeyDescriptionError::TrailingBytes)
	);
	assert_eq!(
		describe_core_storage_key(&[u8::MAX]),
		Err(CoreStorageKeyDescriptionError::InvalidEncoding)
	);
}

#[test]
fn fresh_permission_and_manifest_scopes_keep_their_string_encoding() {
	let caller = ProductId::for_test("app.caller.dot");
	let target = ProductId::for_test("worker.target.dot");
	let cases = [
		(
			CoreStorageKey::account_access_authorization(&caller, &target),
			(128u8, "app.caller.dot", 3u8, "worker.target.dot").encode(),
			"PermissionAuthorization",
			CoreStorageKeyOwner::Product(caller.clone()),
		),
		(
			CoreStorageKey::product_account_access_authorization(&caller, &target),
			(128u8, "caller", 3u8, "target").encode(),
			"PermissionAuthorization",
			CoreStorageKeyOwner::ProductLabel("caller".to_string()),
		),
		(
			CoreStorageKey::product_signature_authorization(
				&caller,
				&target,
				CrossProductSignatureKind::Raw,
			),
			(128u8, "caller", 4u8, "target", 2u8).encode(),
			"PermissionAuthorization",
			CoreStorageKeyOwner::ProductLabel("caller".to_string()),
		),
		(
			CoreStorageKey::product_manifest(&target),
			(12u8, "target").encode(),
			"ProductManifest",
			CoreStorageKeyOwner::ProductLabel("target".to_string()),
		),
	];
	for (key, encoded, kind, owner) in cases {
		assert_eq!(key.encode(), encoded);
		assert_eq!(CoreStorageKey::decode(&mut encoded.as_slice()), Ok(key));
		assert_eq!(
			describe_core_storage_key(&encoded),
			Ok(CoreStorageKeyDescription {
				kind: kind.to_string(),
				owner: Some(owner),
				permission_request: None,
			})
		);
	}
}

#[test]
fn new_sso_storage_slots_cannot_replace_epoca_rows() {
	let root_public_key = [1u8; 32];
	let genesis_hash = [2u8; 32];
	let product_id = "chat.dot".to_string();
	for (key, wire) in [
		(
			CoreStorageKey::NativeChatProducts { root_public_key, genesis_hash },
			(16u8, root_public_key, genesis_hash).encode(),
		),
		(
			CoreStorageKey::ProfileDisclosure { root_public_key, genesis_hash },
			(17u8, root_public_key, genesis_hash).encode(),
		),
		(
			CoreStorageKey::ProfileReferencesReceived {
				root_public_key,
				genesis_hash,
				product_id: product_id.clone(),
			},
			(18u8, root_public_key, genesis_hash, &product_id).encode(),
		),
		(
			CoreStorageKey::ProfilePersonalReferencesReceived { root_public_key, genesis_hash },
			(19u8, root_public_key, genesis_hash).encode(),
		),
		(CoreStorageKey::NotificationReceiving, vec![20]),
		(CoreStorageKey::FundingSessions, vec![21]),
		(CoreStorageKey::FundingSessionsUnreadable, vec![22]),
		(CoreStorageKey::FundingSessionPack, vec![23]),
		(CoreStorageKey::AppManifest { product_label: "chat".into() }, (24u8, "chat").encode()),
		(CoreStorageKey::StackRecord { stack_id: "dot".into() }, (25u8, "dot").encode()),
		(CoreStorageKey::SessionTimes, vec![26]),
		(CoreStorageKey::PendingSessionRotation, vec![27]),
		(CoreStorageKey::UndeliveredGrants, vec![28]),
		(CoreStorageKey::UnscopedProductStorageOwner, vec![29]),
		(CoreStorageKey::RemoteConfigOverrides, vec![30]),
	] {
		let mut input = wire.as_slice();
		assert_eq!(CoreStorageKey::decode(&mut input).unwrap(), key);
		assert!(input.is_empty());
		assert_eq!(key.encode(), wire);
	}
}

#[test]
fn calling_and_epoca_permissions_keep_distinct_storage_slots() {
	let product = ProductId::for_test("chat.dot");
	let network = [1u8; 32];
	let account = [2u8; 32];
	for (request, payload) in [
		(
			PermissionAuthorizationRequest::Calling { network, account },
			(6u8, network, account).encode(),
		),
		(PermissionAuthorizationRequest::ChatAuthority, vec![8]),
		(
			PermissionAuthorizationRequest::StatementStoreAllowance { derivation_index: None },
			vec![9, 0],
		),
		(PermissionAuthorizationRequest::ProfileDisclosure, vec![10]),
	] {
		let mut expected = (128u8, product.as_str()).encode();
		expected.extend_from_slice(&payload);
		let key = CoreStorageKey::permission_authorization(&product, request.clone());
		let mut input = expected.as_slice();
		let decoded = CoreStorageKey::decode(&mut input).unwrap();
		assert!(input.is_empty());
		assert_eq!(decoded, key);
		assert_eq!(key.encode(), expected);
		let CoreStorageKey::PermissionAuthorization { request: stored, .. } = decoded else {
			panic!("permissions must decode as authorization keys");
		};
		assert_eq!(stored.authorization_request(&product), Some(request));
	}
	assert_eq!(RemotePermission::Calling.encode(), vec![7]);
}

#[test]
fn previous_permission_storage_keys_cannot_decode_as_fresh_consent() {
	for request in [
		PermissionAuthorizationRequest::ChatAuthority,
		PermissionAuthorizationRequest::StatementStoreAllowance { derivation_index: None },
		PermissionAuthorizationRequest::ProfileDisclosure,
		PermissionAuthorizationRequest::IdentityDisclosure,
	] {
		let key =
			CoreStorageKey::permission_authorization(&ProductId::for_test("app.dot"), request);
		let mut old_encoding = key.encode();
		assert_eq!(old_encoding[0], 128);
		old_encoding[0] = 2;
		assert!(CoreStorageKey::decode(&mut old_encoding.as_slice()).is_err());
		assert_eq!(
			describe_core_storage_key(&old_encoding),
			Err(CoreStorageKeyDescriptionError::InvalidEncoding),
		);
	}
}

#[test]
fn permission_authorization_keys_separate_product_and_request_variants() {
	let camera = CoreStorageKey::device_permission_authorization(
		&ProductId::for_test("product.dot"),
		&HostDevicePermissionRequest::Camera,
	);
	let other_product = CoreStorageKey::device_permission_authorization(
		&ProductId::for_test("other.dot"),
		&HostDevicePermissionRequest::Camera,
	);
	let remote = CoreStorageKey::remote_permission_authorization(
		&ProductId::for_test("product.dot"),
		&RemotePermissionRequest { permission: RemotePermission::ChainSubmit },
	);
	let identity =
		CoreStorageKey::identity_disclosure_authorization(&ProductId::for_test("product.dot"));
	let other_product_identity =
		CoreStorageKey::identity_disclosure_authorization(&ProductId::for_test("other.dot"));
	let account_access = CoreStorageKey::account_access_authorization(
		&ProductId::for_test("product.dot"),
		&ProductId::for_test("target.dot"),
	);
	let other_target = CoreStorageKey::account_access_authorization(
		&ProductId::for_test("product.dot"),
		&ProductId::for_test("other.dot"),
	);

	assert_ne!(camera, other_product);
	assert_ne!(camera, remote);
	assert_ne!(camera, identity);
	assert_ne!(remote, identity);
	assert_ne!(identity, other_product_identity);
	assert_ne!(account_access, other_target);
	assert_ne!(account_access, camera);
}

#[test]
fn remote_permission_keys_separate_released_and_prototype_legacy_grants() {
	let product = ProductId::for_test("product.dot");
	for (permission, current_index, legacy_index) in [
		(RemotePermission::BalanceAccess, 5u8, 5u8),
		(RemotePermission::NftPurseRead { owner: crate::v01::NftPurseOwner::Root }, 6, 6),
		(RemotePermission::JamPeers { genesis: [7; 32] }, 111, 5),
	] {
		let request = RemotePermissionRequest { permission };
		let current = CoreStorageKey::remote_permission_authorization(&product, &request);
		let mut expected = (128u8, product.as_str(), 111u8).encode();
		let mut payload = request.encode();
		assert_eq!(payload[0], current_index);
		expected.extend_from_slice(&payload);
		assert_eq!(current.encode(), expected);
		assert_eq!(CoreStorageKey::decode(&mut expected.as_slice()), Ok(current.clone()));

		let mut legacy_encoding = (2u8, product.as_str(), 1u8).encode();
		legacy_encoding.extend_from_slice(&payload);
		assert!(CoreStorageKey::decode(&mut legacy_encoding.as_slice()).is_err());
		assert_ne!(current.encode(), legacy_encoding);

		payload[0] = legacy_index;
		let mut prototype_encoding = (2u8, product.as_str(), 1u8).encode();
		prototype_encoding.extend_from_slice(&payload);
		assert_ne!(current.encode(), prototype_encoding);
		assert!(CoreStorageKey::decode(&mut prototype_encoding.as_slice()).is_err());
		assert_eq!(
			CoreStorageKey::permission_authorization(
				&product,
				PermissionAuthorizationRequest::Remote(request),
			),
			current,
		);
	}
}

#[test]
fn remote_domain_candidates_match_legacy_wildcard_coverage() {
	assert_eq!(
		remote_domain_candidates("api.example.com"),
		["api.example.com", "*.example.com", "*"]
	);
	assert_eq!(
		remote_domain_candidates("deep.api.example.com"),
		["deep.api.example.com", "*.api.example.com", "*.example.com", "*"]
	);
	assert_eq!(remote_domain_candidates("example.com"), ["example.com", "*"]);
	assert_eq!(remote_domain_candidates("wallet.dot"), ["wallet.dot", "*"]);
	// A single-label host has no parent to wildcard over.
	assert_eq!(remote_domain_candidates("localhost"), ["localhost", "*"]);
	// A stored pattern resolves to itself, not to a duplicated entry.
	assert_eq!(remote_domain_candidates("*.example.com"), ["*.example.com", "*"]);
	assert_eq!(remote_domain_candidates("*"), ["*"]);
	assert_eq!(remote_domain_candidates("*.com"), ["*.com", "*"]);
	assert_eq!(
		remote_domain_candidates("*.api.example.com"),
		["*.api.example.com", "*.example.com", "*"]
	);
	assert_eq!(remote_domain_candidates("example.co.uk"), ["example.co.uk", "*.co.uk", "*"]);
	assert_eq!(remote_domain_candidates("127.0.0.1"), ["127.0.0.1", "*"]);
	assert_eq!(remote_domain_candidates("[::1]"), ["[::1]", "*"]);
	assert_eq!(
		remote_domain_candidates("DEEP.API.Bücher.Example."),
		[
			"deep.api.xn--bcher-kva.example",
			"*.api.xn--bcher-kva.example",
			"*.xn--bcher-kva.example",
			"*",
		]
	);
	for (pattern, valid) in [
		("example.com", true),
		("localhost", true),
		("127.0.0.1", true),
		("[::1]", true),
		("*", true),
		("*.example.com", true),
		("*.co.uk", true),
		("*.Bücher.example.", true),
		("*.com", false),
		("*.dot", false),
		("*.127.0.0.1", false),
		("*.0.1", false),
		("*.[::1]", false),
		("*..com", false),
		("api.*.com", false),
		("", false),
	] {
		assert_eq!(is_valid_remote_domain_pattern(pattern), valid, "{pattern}");
	}
}

#[test]
fn remote_domain_normalization_is_shared_by_both_ends_of_a_lookup() {
	// The forms enforcement can hand in from a real URL host all collapse
	// onto the one key a grant is stored under.
	for spelling in ["API.Example.COM", "api.example.com.", "  api.example.com  "] {
		assert_eq!(normalize_remote_domain(spelling), "api.example.com");
	}
	// IDNA: a non-ASCII host and its punycode spelling are one site, so
	// they must be one slot and one prompt.
	assert_eq!(normalize_remote_domain("Bücher.example"), "xn--bcher-kva.example");
	assert_eq!(normalize_remote_domain("xn--bcher-kva.example"), "xn--bcher-kva.example");
	// The wildcard marker is not part of the host and survives untouched.
	assert_eq!(normalize_remote_domain("*.Example.COM"), "*.example.com");
	assert_eq!(normalize_remote_domain("*.Bücher.example"), "*.xn--bcher-kva.example");
	assert_eq!(normalize_remote_domain("*"), "*");
	// A canonicalized bundle keys the same as the candidate list built from
	// a live host, which is what makes the grant visible to enforcement.
	assert_eq!(
		CoreStorageKey::remote_domain_authorization(
			&ProductId::for_test("product.dot"),
			"API.Example.COM."
		),
		CoreStorageKey::remote_domain_authorization(
			&ProductId::for_test("product.dot"),
			&remote_domain_candidates("api.example.com.")[0]
		)
	);
}

#[test]
fn remote_domain_authorization_key_matches_the_one_element_bundle() {
	// Enforcement keys a single host; a product granting that one domain
	// must land in the same slot, or the grant is invisible to the gate.
	assert_eq!(
		CoreStorageKey::remote_domain_authorization(
			&ProductId::for_test("product.dot"),
			"Example.COM"
		),
		CoreStorageKey::remote_permission_authorization(
			&ProductId::for_test("product.dot"),
			&RemotePermissionRequest {
				permission: RemotePermission::Remote { domains: vec!["example.com".to_string()] },
			}
		)
	);
	assert_ne!(
		CoreStorageKey::remote_domain_authorization(
			&ProductId::for_test("product.dot"),
			"example.com"
		),
		CoreStorageKey::remote_domain_authorization(
			&ProductId::for_test("product.dot"),
			"*.example.com"
		)
	);
	assert_ne!(
		CoreStorageKey::remote_domain_authorization(
			&ProductId::for_test("product.dot"),
			"example.com"
		),
		CoreStorageKey::remote_domain_authorization(
			&ProductId::for_test("other.dot"),
			"example.com"
		)
	);
}

#[test]
fn remote_permission_authorization_key_canonicalizes_domain_sets() {
	let unsorted = RemotePermissionRequest {
		permission: RemotePermission::Remote {
			domains: vec!["b.example.com".into(), "a.example.com".into()],
		},
	};
	let sorted = RemotePermissionRequest {
		permission: RemotePermission::Remote {
			domains: vec!["a.example.com".into(), "b.example.com".into()],
		},
	};
	assert_eq!(
		CoreStorageKey::remote_permission_authorization(
			&ProductId::for_test("product.dot"),
			&unsorted
		),
		CoreStorageKey::remote_permission_authorization(
			&ProductId::for_test("product.dot"),
			&sorted
		)
	);

	let mixed = RemotePermissionRequest {
		permission: RemotePermission::Remote {
			domains: vec!["Example.COM".into(), "a.com".into(), "a.com".into()],
		},
	};
	let canonical = RemotePermissionRequest {
		permission: RemotePermission::Remote {
			domains: vec!["a.com".into(), "example.com".into()],
		},
	};
	assert_eq!(
		CoreStorageKey::remote_permission_authorization(
			&ProductId::for_test("product.dot"),
			&mixed
		),
		CoreStorageKey::remote_permission_authorization(
			&ProductId::for_test("product.dot"),
			&canonical
		)
	);
}

#[test]
fn remote_permission_authorization_key_handles_separator_chars_in_domains() {
	let injecting = RemotePermissionRequest {
		permission: RemotePermission::Remote {
			domains: vec!["a|b".into(), "c,d".into(), "remote:web-rtc".into()],
		},
	};
	let benign_same_set = RemotePermissionRequest {
		permission: RemotePermission::Remote { domains: vec!["x".into(), "y".into(), "z".into()] },
	};
	let injecting_key = CoreStorageKey::remote_permission_authorization(
		&ProductId::for_test("product.dot"),
		&injecting,
	);
	let benign_key = CoreStorageKey::remote_permission_authorization(
		&ProductId::for_test("product.dot"),
		&benign_same_set,
	);
	assert_ne!(injecting_key, benign_key);

	let webrtc = RemotePermissionRequest { permission: RemotePermission::WebRtc };
	assert_ne!(
		injecting_key,
		CoreStorageKey::remote_permission_authorization(
			&ProductId::for_test("product.dot"),
			&webrtc
		)
	);

	let injecting_reordered = RemotePermissionRequest {
		permission: RemotePermission::Remote {
			domains: vec!["remote:web-rtc".into(), "c,d".into(), "a|b".into()],
		},
	};
	assert_eq!(
		injecting_key,
		CoreStorageKey::remote_permission_authorization(
			&ProductId::for_test("product.dot"),
			&injecting_reordered
		)
	);
}

/// A host decodes reviews with its own codec. If a discriminant moves, a
/// host one version apart shows the user a different consent prompt from
/// the one its answer approves.
#[test]
fn review_discriminants_do_not_move() {
	let discriminants = [
		UserConfirmationReview::AccountAccess(AccountAccessReview {
			requesting_product_id: ProductId::for_test("caller.dot"),
			target_product_id: ProductId::for_test("target.dot"),
		}),
		UserConfirmationReview::ProductSubtree(ProductSubtreeReview {
			product_id: ProductId::for_test("caller.dot"),
		}),
	]
	.map(|review| review.encode()[0]);

	assert_eq!(discriminants, [9, 11]);
}

fn text_message(message_id: &str) -> ChatMessage {
	ChatMessage {
		message_id: message_id.to_string(),
		origin: ChatMessageOrigin { participant_id: "product".to_string() },
		timestamp: 1,
		body: ChatMessageBody::Text { text: "hi".to_string() },
		status: truapi::latest::ChatMessageStatus::Sent,
		reply: None,
		edited_at: None,
		reactions: Vec::new(),
		request: false,
	}
}

fn image_item(resource: ChatResource) -> ChatMediaItem {
	ChatMediaItem::Image {
		resource,
		meta: ChatMediaMeta {
			mime_type: "image/png".to_string(),
			size_bytes: None,
			width: None,
			height: None,
			placeholder: None,
			alt: None,
			duration_ms: None,
		},
	}
}

fn hop(node: &str, size: u64) -> ChatResource {
	ChatResource::Hop { identifier: [1; 32], ticket: [2; 32], node: node.to_string(), size }
}

/// The HOP node the test stack lists.
const LISTED_HOP_NODE: &str = "wss://hop.example";

/// The HOP nodes of a test stack that lists [`LISTED_HOP_NODE`].
fn listed_hop_nodes() -> Vec<String> {
	vec![LISTED_HOP_NODE.to_string()]
}

// A host connects to the node of a HOP file, so the node must be one the stack
// lists, and reaches the host as the stack writes it.
#[test]
fn the_node_of_a_hop_file_is_one_the_stack_lists() {
	let listed = listed_hop_nodes();
	let unlisted = Err(ChatFieldError::UnlistedHopNode { field: "media" });

	assert_eq!(
		validate_chat_media_resource("media", hop(LISTED_HOP_NODE, 1_000), &listed),
		Ok(hop(LISTED_HOP_NODE, 1_000))
	);
	for node in ["wss://other.example", " wss://hop.example ", "wss://hop.example/", ""] {
		assert_eq!(
			validate_chat_media_resource("media", hop(node, 1_000), &listed),
			unlisted,
			"{node:?} is not written as the stack lists it"
		);
	}
	assert_eq!(
		validate_chat_media_resource("media", hop(LISTED_HOP_NODE, 1_000), &[]),
		unlisted,
		"a stack that lists no HOP node leaves no node a host may connect to"
	);
}

// A HOP file has at least one byte and at most what the native chat sends.
#[test]
fn a_hop_file_is_bounded_in_size() {
	let listed = listed_hop_nodes();
	assert_eq!(
		validate_chat_media_resource(
			"media",
			hop(LISTED_HOP_NODE, CHAT_HOP_FILE_MAX_BYTES),
			&listed
		),
		Ok(hop(LISTED_HOP_NODE, CHAT_HOP_FILE_MAX_BYTES))
	);
	assert_eq!(
		validate_chat_media_resource(
			"media",
			hop(LISTED_HOP_NODE, CHAT_HOP_FILE_MAX_BYTES + 1),
			&listed
		),
		Err(ChatFieldError::TooLong { field: "media", limit: CHAT_HOP_FILE_MAX_BYTES as usize })
	);
	// A file with zero bytes is empty, not too long.
	assert_eq!(
		validate_chat_media_resource("media", hop(LISTED_HOP_NODE, 0), &listed),
		Err(ChatFieldError::Empty { field: "media" })
	);
}

// The core checks every media item, wherever a message carries one.
#[test]
fn a_feed_update_or_preview_names_only_listed_hop_nodes() {
	let listed = listed_hop_nodes();
	let unlisted = ChatFieldError::UnlistedHopNode { field: "media" };
	let with_media = |node: &str| ChatMessageBody::RichText {
		text: None,
		media: vec![image_item(hop(node, 1))],
	};
	let new_message = |node: &str| {
		ChatFeedUpdate::New(ChatMessage { body: with_media(node), ..text_message("m1") })
	};
	let edit = |node: &str| ChatFeedUpdate::Edited {
		message_id: "m1".to_string(),
		body: with_media(node),
		edited_at: 2,
	};
	let preview = |node: &str| ChatRoomPreview {
		timestamp: None,
		badge: None,
		last_message: Some(ChatPreviewMessage {
			message_id: "m1".to_string(),
			origin: ChatMessageOrigin { participant_id: "product".to_string() },
			timestamp: 1,
			body: with_media(node),
			status: truapi::latest::ChatMessageStatus::Sent,
			reply_to: None,
			edited_at: None,
			request: false,
		}),
		last_reaction: None,
		unseen_reactions: 0,
		pinned: false,
		activity: None,
	};

	assert_eq!(
		validate_chat_feed_update(new_message(LISTED_HOP_NODE), &listed),
		Ok(new_message(LISTED_HOP_NODE))
	);
	assert_eq!(
		validate_chat_feed_update(edit(LISTED_HOP_NODE), &listed),
		Ok(edit(LISTED_HOP_NODE))
	);
	assert_eq!(
		validate_chat_room_preview(preview(LISTED_HOP_NODE), &listed),
		Ok(preview(LISTED_HOP_NODE))
	);
	let other = "wss://other.example";
	assert_eq!(validate_chat_feed_update(new_message(other), &listed), Err(unlisted.clone()));
	assert_eq!(validate_chat_feed_update(edit(other), &listed), Err(unlisted.clone()));
	assert_eq!(validate_chat_room_preview(preview(other), &listed), Err(unlisted.clone()));
	assert_eq!(validate_chat_feed_update(new_message(LISTED_HOP_NODE), &[]), Err(unlisted));
}

// The host shows the length of a video, so the validation must keep it.
#[test]
fn a_video_keeps_its_length() {
	let video = ChatMediaItem::Video {
		resource: hop(LISTED_HOP_NODE, 1_000),
		meta: ChatMediaMeta {
			mime_type: "video/mp4".to_string(),
			size_bytes: None,
			width: None,
			height: None,
			placeholder: None,
			alt: None,
			duration_ms: Some(12_000),
		},
	};
	assert_eq!(validate_chat_media_item(video.clone(), &listed_hop_nodes()), Ok(video));
}

#[test]
fn a_message_carries_at_most_the_media_budget() {
	let many = |count| ChatMessageBody::RichText {
		text: None,
		media: (0..count).map(|_| image_item(hop(LISTED_HOP_NODE, 1))).collect(),
	};
	validate_chat_message_body(many(CHAT_MEDIA_MAX), &listed_hop_nodes())
		.expect("a message carries as many media items as the budget allows");
	assert_eq!(
		validate_chat_message_body(many(CHAT_MEDIA_MAX + 1), &listed_hop_nodes()),
		Err(ChatFieldError::TooMany { field: "media", limit: CHAT_MEDIA_MAX })
	);
}

// A custom body gets the checks of a custom message that a product posts,
// and the host shows its `alt` where it shows the `alt` of a post.
#[test]
fn a_custom_body_is_screened_like_a_posted_custom_message() {
	let custom =
		|message_type: &str, payload: Vec<u8>, alt: Option<&str>| ChatMessageBody::Custom {
			message: ChatCustomBody { message_type: message_type.to_string(), payload },
			alt: alt.map(str::to_string),
		};
	assert_eq!(
		validate_chat_message_body(custom("poll", vec![1], Some(" A poll ")), &[]),
		Ok(custom("poll", vec![1], Some("A poll")))
	);
	assert_eq!(
		validate_chat_message_body(custom(" poll ", vec![1], None), &[]),
		Err(ChatFieldError::NotCanonical { field: "messageType" }),
		"the product's renderer reads the type back, so it is not rewritten"
	);
	assert_eq!(
		validate_chat_message_body(custom("poll", vec![1], Some("")), &[]),
		Ok(custom("poll", vec![1], None))
	);
	assert_eq!(
		validate_chat_message_body(custom("poll", vec![1], Some("a\u{202e}b")), &[]),
		Err(ChatFieldError::UnsafeCharacter { field: "alt" })
	);
	assert_eq!(
		validate_chat_message_body(custom("  ", Vec::new(), None), &[]),
		Err(ChatFieldError::Empty { field: "messageType" })
	);
	assert_eq!(
		validate_chat_message_body(
			custom("poll", vec![0; CHAT_CUSTOM_PAYLOAD_MAX_BYTES + 1], None),
			&[]
		),
		Err(ChatFieldError::TooLong { field: "payload", limit: CHAT_CUSTOM_PAYLOAD_MAX_BYTES })
	);
}

// `text` is the field a product shrinks by sending less, so its size
// rejection keeps that name for `MessageTooLarge`.
#[test]
fn a_message_body_is_bounded_in_text() {
	let text = |len| ChatMessageBody::Text { text: "x".repeat(len) };
	validate_chat_message_body(text(CHAT_BODY_MAX_BYTES), &[])
		.expect("a text as long as the budget allows is a message");
	assert_eq!(
		validate_chat_message_body(text(CHAT_BODY_MAX_BYTES + 1), &[]),
		Err(ChatFieldError::TooLong { field: "text", limit: CHAT_BODY_MAX_BYTES })
	);
	let caption = ChatMessageBody::RichText {
		text: Some("x".repeat(CHAT_BODY_MAX_BYTES + 1)),
		media: Vec::new(),
	};
	assert_eq!(
		validate_chat_message_body(caption, &[]),
		Err(ChatFieldError::TooLong { field: "text", limit: CHAT_BODY_MAX_BYTES })
	);
}

#[test]
fn a_message_is_screened_in_every_identifier_and_bounded_in_reactions() {
	assert_eq!(
		validate_chat_message(text_message(" m1 "), &[]),
		Err(ChatFieldError::NotCanonical { field: "messageId" })
	);
	assert_eq!(
		validate_chat_message(text_message("m\u{200d}1"), &[]),
		Err(ChatFieldError::UnsafeCharacter { field: "messageId" })
	);
	let reacted = |count: usize| ChatMessage {
		reactions: (0..count)
			.map(|index| ChatReactionSummary {
				// One distinct emoji of the Emoticons block for each reaction.
				emoji: char::from_u32(0x1f600 + index as u32).expect("an emoji").to_string(),
				count: 1,
				reacted_by_user: false,
				unseen: false,
			})
			.collect(),
		..text_message("m1")
	};
	assert!(validate_chat_message(reacted(CHAT_REACTIONS_MAX), &[]).is_ok());
	assert_eq!(
		validate_chat_message(reacted(CHAT_REACTIONS_MAX + 1), &[]),
		Err(ChatFieldError::TooMany { field: "reactions", limit: CHAT_REACTIONS_MAX })
	);
	assert_eq!(
		validate_chat_feed_update(
			ChatFeedUpdate::ReactionPlaced {
				message_id: "m1".to_string(),
				participant_id: "user\u{202e}".to_string(),
				emoji: "👍".to_string(),
			},
			&[]
		),
		Err(ChatFieldError::UnsafeCharacter { field: "participantId" })
	);
}

// A deletion names its message as each other update does.
#[test]
fn a_deletion_names_a_screened_message() {
	let deleted = |id: &str| ChatFeedUpdate::Deleted { message_id: id.to_string() };
	assert_eq!(validate_chat_feed_update(deleted("m1"), &[]), Ok(deleted("m1")));
	assert_eq!(
		validate_chat_feed_update(deleted(" m1 "), &[]),
		Err(ChatFieldError::NotCanonical { field: "messageId" })
	);
	assert_eq!(
		validate_chat_feed_update(deleted("m\u{202e}1"), &[]),
		Err(ChatFieldError::UnsafeCharacter { field: "messageId" })
	);
}

/// A v2 product reads its ids back, so the core passes an id on byte for byte
/// or refuses it. It never answers with a spelling the product did not write.
#[test]
fn a_v2_identifier_is_refused_rather_than_rewritten() {
	for id in ["m1", "caf\u{e9}", "\u{65e5}\u{672c}", "\u{1f3b2}"] {
		assert_eq!(check_chat_identifier("messageId", id), Ok(id.to_string()), "{id:?}");
	}
	for id in [" m1", "m1 ", "\tm1", "cafe\u{301}"] {
		assert_eq!(
			check_chat_identifier("messageId", id),
			Err(ChatFieldError::NotCanonical { field: "messageId" }),
			"{id:?}"
		);
	}
	assert_eq!(
		check_chat_identifier("messageId", ""),
		Err(ChatFieldError::Empty { field: "messageId" })
	);
	for id in ["m\u{202e}1", "m\u{200d}1"] {
		assert_eq!(
			check_chat_identifier("messageId", id),
			Err(ChatFieldError::UnsafeCharacter { field: "messageId" }),
			"{id:?}"
		);
	}
	assert_eq!(
		check_chat_identifier("messageId", &"m".repeat(CHAT_FIELD_MAX_BYTES + 1)),
		Err(ChatFieldError::TooLong { field: "messageId", limit: CHAT_FIELD_MAX_BYTES })
	);
}

/// A v1 product was built against a screen that rewrites its ids, and keeps
/// it: a press of an action it posted reports the id the screen made.
#[test]
fn a_v1_identifier_is_still_rewritten() {
	assert_eq!(normalize_chat_identifier("roomId", " cafe\u{301} "), Ok("caf\u{e9}".to_string()));
	let actions = |action_id: &str| {
		ChatMessageContent::Actions(ChatActions {
			text: None,
			actions: vec![ChatAction { action_id: action_id.to_string(), title: "OK".to_string() }],
			layout: truapi::latest::ChatActionLayout::Column,
		})
	};
	assert_eq!(validate_chat_message_content(actions(" approve")), Ok(actions("approve")));
}

/// Both spellings of an accented letter draw the same, so a v2 display name
/// keeps the one the product wrote. It is still trimmed, bounded and screened.
/// A v1 name keeps NFC.
#[test]
fn a_v2_name_keeps_the_spelling_the_product_wrote() {
	let decomposed = "Cafe\u{301}";
	let precomposed = "Caf\u{e9}";
	for name in [decomposed, precomposed] {
		assert_eq!(validate_chat_name_as_written("name", name), Ok(name.to_string()));
		assert_eq!(validate_chat_name("name", name), Ok(precomposed.to_string()));
	}
	assert_eq!(validate_chat_name_as_written("name", " Lobby "), Ok("Lobby".to_string()));
	assert_eq!(
		validate_chat_name_as_written("name", "Lob\u{202e}by"),
		Err(ChatFieldError::UnsafeCharacter { field: "name" })
	);
	assert_eq!(
		validate_chat_name_as_written("name", &"n".repeat(CHAT_FIELD_MAX_BYTES + 1)),
		Err(ChatFieldError::TooLong { field: "name", limit: CHAT_FIELD_MAX_BYTES })
	);

	let metadata = |name: &str| ChatRoomMetadata {
		name: name.to_string(),
		description: None,
		icon: ChatIconChange::Keep,
		placeholder: None,
	};
	assert_eq!(validate_chat_room_metadata(metadata(decomposed)), Ok(metadata(decomposed)));
	let alt = ChatMessageBody::Custom {
		message: ChatCustomBody { message_type: "poll".to_string(), payload: vec![1] },
		alt: Some(decomposed.to_string()),
	};
	assert_eq!(validate_chat_message_body(alt.clone(), &[]), Ok(alt));
}

#[test]
fn room_declarations_are_bounded_as_the_limits_say() {
	let metadata = |description: usize| ChatRoomMetadata {
		name: "Support".to_string(),
		description: Some("x".repeat(description)),
		icon: ChatIconChange::Keep,
		placeholder: None,
	};
	validate_chat_room_metadata(metadata(CHAT_DESCRIPTION_MAX_BYTES))
		.expect("a description at the bound is a description");
	assert_eq!(
		validate_chat_room_metadata(metadata(CHAT_DESCRIPTION_MAX_BYTES + 1)),
		Err(ChatFieldError::TooLong { field: "description", limit: CHAT_DESCRIPTION_MAX_BYTES })
	);
	assert_eq!(
		validate_chat_room_metadata(ChatRoomMetadata {
			name: "x".repeat(CHAT_FIELD_MAX_BYTES + 1),
			..metadata(0)
		}),
		Err(ChatFieldError::TooLong { field: "name", limit: CHAT_FIELD_MAX_BYTES })
	);
	// A new icon is screened as the icon of `create_room` is. Keeping and
	// removing it carry no image.
	let icon = |icon: ChatIconChange| ChatRoomMetadata { icon, ..metadata(0) };
	let inline = ImageSource::Inline(PNG.to_vec());
	let cid = crate::BulletinCid::from([7; 32]).to_string();
	for change in [
		ChatIconChange::Keep,
		ChatIconChange::Remove,
		ChatIconChange::Set(inline.clone()),
		ChatIconChange::Set(ImageSource::Bulletin(cid.clone())),
	] {
		assert_eq!(validate_chat_room_metadata(icon(change.clone())), Ok(icon(change)));
	}
	assert_eq!(
		validate_chat_room_metadata(icon(ChatIconChange::Set(ImageSource::Archive(
			"../room.png".to_string()
		)))),
		Err(ChatFieldError::NotAResource { field: "icon" })
	);

	// The core bounds the empty-room text as it bounds a description.
	let placeholder = |text: String| ChatRoomMetadata { placeholder: Some(text), ..metadata(0) };
	validate_chat_room_metadata(placeholder("x".repeat(CHAT_DESCRIPTION_MAX_BYTES)))
		.expect("an empty-room text at the bound is an empty-room text");
	assert_eq!(
		validate_chat_room_metadata(placeholder("x".repeat(CHAT_DESCRIPTION_MAX_BYTES + 1))),
		Err(ChatFieldError::TooLong { field: "placeholder", limit: CHAT_DESCRIPTION_MAX_BYTES })
	);

	// An image badge has the sources of an icon. An activity line is display
	// text that says something.
	let bare = ChatRoomPreview {
		timestamp: None,
		badge: None,
		last_message: None,
		last_reaction: None,
		unseen_reactions: 0,
		pinned: true,
		activity: None,
	};
	let badge = |icon: ImageSource| ChatRoomPreview {
		badge: Some(ChatRoomBadge::Image { icon }),
		..bare.clone()
	};
	for image in [ImageSource::Bulletin(cid.clone()), inline.clone()] {
		assert_eq!(validate_chat_room_preview(badge(image.clone()), &[]), Ok(badge(image)));
	}
	assert_eq!(
		validate_chat_room_preview(badge(ImageSource::Inline(Vec::new())), &[]),
		Err(ChatFieldError::NotAResource { field: "badge" })
	);
	assert_eq!(
		validate_chat_room_preview(
			badge(ImageSource::Bulletin("https://icons.example/live.png".to_string())),
			&[]
		),
		Err(ChatFieldError::NotAResource { field: "badge" })
	);
	let activity = |text: &str| ChatRoomPreview {
		activity: Some(ChatRoomActivity { text: text.to_string(), ongoing: true }),
		..bare.clone()
	};
	assert_eq!(
		validate_chat_room_preview(activity("Ben is typing"), &[]),
		Ok(activity("Ben is typing"))
	);
	assert_eq!(
		validate_chat_room_preview(activity(" "), &[]),
		Err(ChatFieldError::Empty { field: "activity" })
	);
	assert_eq!(
		validate_chat_room_preview(activity("Ben\u{202e} is typing"), &[]),
		Err(ChatFieldError::UnsafeCharacter { field: "activity" })
	);

	// The preview carries messages, screened as a page message is.
	let preview_message = |message_id: &str, reply_to: Option<&str>| ChatPreviewMessage {
		message_id: message_id.to_string(),
		origin: ChatMessageOrigin { participant_id: "product".to_string() },
		timestamp: 1,
		body: ChatMessageBody::Text { text: "hi".to_string() },
		status: truapi::latest::ChatMessageStatus::Sent,
		reply_to: reply_to.map(str::to_string),
		edited_at: None,
		request: false,
	};
	let preview = |message: ChatPreviewMessage| ChatRoomPreview {
		timestamp: None,
		badge: None,
		last_message: None,
		last_reaction: Some(ChatPreviewReaction {
			emoji: "👍".to_string(),
			by_user: false,
			message: Some(message),
			removed: false,
		}),
		unseen_reactions: 1,
		pinned: false,
		activity: None,
	};
	validate_chat_room_preview(preview(preview_message("m1", Some("m0"))), &[])
		.expect("a reaction preview names a message that replies to another");
	assert_eq!(
		validate_chat_room_preview(preview(preview_message("m\u{202e}1", None)), &[]),
		Err(ChatFieldError::UnsafeCharacter { field: "messageId" })
	);
	assert_eq!(
		validate_chat_room_preview(preview(preview_message("m1", Some("m\u{202e}0"))), &[]),
		Err(ChatFieldError::UnsafeCharacter { field: "reply" })
	);
}

/// The first bytes of an image of each inline format, and of a GIF, which has
/// no image source.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 0x10];
const WEBP: &[u8] = b"RIFF\x0c\0\0\0WEBPVP8 ";
const GIF: &[u8] = b"GIF89a\x01\0\x01\0";

// A host draws a v2 room image from its bytes, a Bulletin preimage or a file of
// the product's archive, never from a URL the product chose. The core passes an
// accepted image on unchanged.
#[test]
fn a_v2_image_is_inline_bytes_a_bulletin_cid_or_an_archive_path() {
	let cid = crate::BulletinCid::from([7; 32]).to_string();
	let accepted = [
		ImageSource::Inline(PNG.to_vec()),
		ImageSource::Inline(JPEG.to_vec()),
		ImageSource::Inline(WEBP.to_vec()),
		ImageSource::Inline([PNG, &vec![0; CHAT_ICON_MAX_BYTES - PNG.len()]].concat()),
		ImageSource::Bulletin(cid.clone()),
		ImageSource::Archive("assets/room-icon.png".to_string()),
		ImageSource::Archive("caf\u{e9}.webp".to_string()),
	];
	for image in accepted {
		assert_eq!(validate_chat_image("icon", image.clone()), Ok(image));
	}

	let refused = [
		(ImageSource::Inline(Vec::new()), "it carries no image"),
		(ImageSource::Inline(GIF.to_vec()), "a GIF image has no image source"),
		(ImageSource::Inline(b"<svg onload=x>".to_vec()), "an SVG image can carry script"),
		(ImageSource::Bulletin(cid.to_uppercase()), "a CID has one text form"),
		(ImageSource::Bulletin(format!(" {cid}")), "a CID has one text form"),
		(
			ImageSource::Bulletin(
				"bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi".to_string(),
			),
			"a CID of another codec names no Bulletin preimage",
		),
		(ImageSource::Bulletin("https://icons.example/room.png".to_string()), "a URL is no CID"),
		(ImageSource::Archive(String::new()), "it names no file"),
		(ImageSource::Archive("/etc/hosts".to_string()), "a path is relative to the archive"),
		(ImageSource::Archive("../secret.png".to_string()), "a path stays in the archive"),
		(ImageSource::Archive("assets/./icon.png".to_string()), "a path has one spelling"),
		(ImageSource::Archive("assets//icon.png".to_string()), "a path has one spelling"),
		(ImageSource::Archive("assets\\icon.png".to_string()), "`/` separates a path"),
		(ImageSource::Archive("icon\u{202e}gnp.png".to_string()), "a path is not display text"),
		(
			ImageSource::Archive(format!("{}.png", "a".repeat(CHAT_URL_MAX_BYTES))),
			"a path is bounded",
		),
	];
	for (image, reason) in refused {
		assert_eq!(
			validate_chat_image("icon", image.clone()),
			Err(ChatFieldError::NotAResource { field: "icon" }),
			"{image:?}: {reason}"
		);
	}
	assert_eq!(
		validate_chat_image(
			"icon",
			ImageSource::Inline([PNG, &vec![0; CHAT_ICON_MAX_BYTES + 1 - PNG.len()]].concat())
		),
		Err(ChatFieldError::TooLong { field: "icon", limit: CHAT_ICON_MAX_BYTES }),
		"an image past the budget is refused for its size"
	);
	// The parser reads all of its text before it refuses it, so the budget
	// bounds that work.
	assert_eq!(
		validate_chat_image(
			"icon",
			ImageSource::Bulletin(format!("b{}", "a".repeat(CHAT_ICON_MAX_BYTES)))
		),
		Err(ChatFieldError::TooLong { field: "icon", limit: CHAT_ICON_MAX_BYTES }),
		"a CID past the budget is refused for its size before it is parsed"
	);
	assert_eq!(
		validate_chat_image(
			"icon",
			ImageSource::Bulletin(format!("b{}", "a".repeat(CHAT_ICON_MAX_BYTES - 1)))
		),
		Err(ChatFieldError::NotAResource { field: "icon" }),
		"text within the budget is a CID only when it parses as one"
	);
}

// A product built against the first SDK sends its icon as text. The core keeps
// the rules that text shipped with, so no room that it created before fails
// now, and no icon that it refused is accepted now.
#[test]
fn a_v1_room_icon_keeps_its_rules_and_names_an_image_or_none() {
	use base64::{Engine, engine::general_purpose::STANDARD};

	let inline = |media_type: &str, bytes: &[u8]| {
		format!("data:{media_type};base64,{}", STANDARD.encode(bytes))
	};
	for (media_type, bytes) in [("image/png", PNG), ("image/jpeg", JPEG), ("image/webp", WEBP)] {
		assert_eq!(
			legacy_chat_room_icon(&inline(media_type, bytes)),
			Ok(Some(ImageSource::Inline(bytes.to_vec()))),
			"a {media_type} icon arrives as its bytes"
		);
	}
	for no_icon in [
		String::new(),
		"  ".to_string(),
		"https://icons.example/room.png".to_string(),
		inline("image/gif", GIF),
		inline("image/avif", b"\0\0\0\x1cftypavif"),
		inline("image/png", GIF),
		"data:image/png;base64,@@@@".to_string(),
		"data:image/png,%89PNG%0D%0A%1A%0A".to_string(),
	] {
		assert_eq!(legacy_chat_room_icon(&no_icon), Ok(None), "{no_icon:?} names no image");
	}
	for (refused, error) in [
		("J", ChatFieldError::RejectedScheme { field: "icon" }),
		("javascript:alert(1)", ChatFieldError::RejectedScheme { field: "icon" }),
		("data:image/svg+xml;base64,PHN2Zz4=", ChatFieldError::RejectedScheme { field: "icon" }),
		("http://icons.example/room.png", ChatFieldError::RejectedScheme { field: "icon" }),
	] {
		assert_eq!(legacy_chat_room_icon(refused), Err(error), "{refused:?} stays refused");
	}
}

// A host whose `create_room` takes the icon as text reads the inline image it
// drew before, byte for byte.
#[test]
fn the_text_form_of_a_room_icon_is_the_icon_a_v1_product_sent() {
	let sent = format!(
		"data:image/png;base64,{}",
		base64::Engine::encode(&base64::engine::general_purpose::STANDARD, PNG)
	);
	let image = legacy_chat_room_icon(&sent).expect("a PNG icon");
	assert_eq!(chat_room_icon_text(image.as_ref()), sent);

	let cid = crate::BulletinCid::from([7; 32]).to_string();
	assert_eq!(chat_room_icon_text(Some(&ImageSource::Bulletin(cid.clone()))), cid);
	assert_eq!(chat_room_icon_text(Some(&ImageSource::Archive("icon.png".to_string()))), "");
	assert_eq!(chat_room_icon_text(None), "");
}

// The core screens the quote of a reply as it screens the message that it
// quotes.
#[test]
fn the_quote_of_a_reply_is_screened() {
	let quoting = |participant_id: &str| ChatMessage {
		reply: Some(ChatReply {
			message_id: "m0".to_string(),
			preview: Some(ChatReplyPreview {
				origin: ChatMessageOrigin { participant_id: participant_id.to_string() },
				body: ChatMessageBody::Text { text: "earlier".to_string() },
			}),
		}),
		..text_message("m1")
	};

	assert_eq!(validate_chat_message(quoting("contact"), &[]), Ok(quoting("contact")));
	assert_eq!(
		validate_chat_message(quoting(" contact "), &[]),
		Err(ChatFieldError::NotCanonical { field: "participantId" })
	);
	assert_eq!(
		validate_chat_message(quoting("con\u{202e}tact"), &[]),
		Err(ChatFieldError::UnsafeCharacter { field: "participantId" })
	);
}

/// A chat host with only the callbacks that have no default.
struct ChatHostWithoutDeclarations;

#[async_trait::async_trait]
impl ChatPlatform for ChatHostWithoutDeclarations {
	async fn create_chat_room(
		&self,
		_product: &ProductContext,
		_room_id: String,
		_request: HostChatCreateRoomRequest,
	) -> Result<ChatRoomRegistrationStatus, HostChatCreateRoomError> {
		unimplemented!("not used by this test")
	}

	async fn register_chat_bot(
		&self,
		_product: &ProductContext,
		_request: HostChatRegisterBotRequest,
	) -> Result<HostChatRegisterBotResponse, HostChatRegisterBotError> {
		unimplemented!("not used by this test")
	}

	async fn post_chat_message(
		&self,
		_product: &ProductContext,
		_request: HostChatPostMessageRequest,
	) -> Result<HostChatPostMessageResponse, HostChatPostMessageError> {
		unimplemented!("not used by this test")
	}

	async fn set_chat_room_footer(
		&self,
		_product: &ProductContext,
		_request: HostChatSetRoomFooterRequest,
	) -> Result<(), GenericError> {
		unimplemented!("not used by this test")
	}

	fn subscribe_chat_rooms(
		&self,
		_product: &ProductContext,
	) -> BoxStream<'static, Result<HostChatListSubscribeItem, GenericError>> {
		unimplemented!("not used by this test")
	}

	async fn chat_room(
		&self,
		_product: &ProductContext,
		_room_id: String,
	) -> Result<ChatRoomState, GenericError> {
		unimplemented!("not used by this test")
	}
}

// The Rust defaults have the same contract as the Swift and Kotlin bridges.
// A host without the declaration callbacks answers `Unsupported` for every
// change, the metadata too, so a product can tell it from a failure. The
// configuration itself arrives in `create_chat_room` and goes back through
// `chat_room`, which have no default.
#[test]
fn a_chat_host_without_declarations_answers_unsupported_for_each_change() {
	let host = ChatHostWithoutDeclarations;
	let product = ProductContext::new(ProductId::for_test("chat.dot"));
	let unsupported = Ok(ChatRoomChangeOutcome::Unsupported);

	assert_eq!(
		futures::executor::block_on(host.set_chat_room_metadata(
			&product,
			HostChatSetRoomMetadataRequest {
				room_id: "support".to_string(),
				metadata: ChatRoomMetadata {
					name: "Support".to_string(),
					description: None,
					icon: ChatIconChange::Keep,
					placeholder: None,
				},
			},
		)),
		unsupported
	);
	assert_eq!(
		futures::executor::block_on(host.set_chat_room_preview(
			&product,
			HostChatSetRoomPreviewRequest {
				room_id: "support".to_string(),
				preview: ChatRoomPreview {
					timestamp: None,
					badge: None,
					last_message: None,
					last_reaction: None,
					unseen_reactions: 0,
					pinned: false,
					activity: None,
				},
			},
		)),
		unsupported
	);
	assert_eq!(
		futures::executor::block_on(host.delete_chat_room(
			&product,
			HostChatDeleteRoomRequest { room_id: "support".to_string() },
		)),
		unsupported
	);
	assert_eq!(
		futures::executor::block_on(host.update_chat_feed(
			&product,
			HostChatUpdateFeedRequest {
				room_id: "support".to_string(),
				update: ChatFeedUpdate::Deleted { message_id: "m1".to_string() },
			},
			true,
		)),
		Ok(ChatFeedOutcome::Unsupported)
	);
}

/// A paired request is refused before the prompt if its review names a product
/// the stack does not serve. For that, each review must list the caller and
/// every product whose account or context it asks about. The caller comes
/// first because the prompt is titled with the first product listed.
#[test]
fn a_review_names_the_caller_and_every_product_it_asks_about() {
	use crate::test_support::{
		account_id, product_proof_context, raw_payload, ring_location_fixture, sign_payload_data,
	};

	let caller = || ProductId::for_test("caller.dot");
	let owner = account_id("owner.dot", 0);
	let both = vec!["caller.dot", "owner.dot"];
	let legacy_signer = || "5LegacySigner".to_string();
	let legacy_raw =
		|| HostSignRawWithLegacyAccountRequest { signer: legacy_signer(), payload: raw_payload() };
	let legacy_transaction = || LegacyAccountTxPayload {
		signer: [2; 32],
		genesis_hash: [1; 32],
		call_data: vec![],
		extensions: vec![],
		tx_ext_version: 0,
	};
	let purse_drain = |owner| NftPurseDrainReview {
		calling_product_id: caller(),
		from_purse: 0,
		owner,
		item_count: 1,
		destination: NftPurseDrainDestination::Cheque,
	};
	let reviews = [
		(
			UserConfirmationReview::SignPayload(SignPayloadReview::Product {
				calling_product_id: Some(caller()),
				request: Box::new(HostSignPayloadRequest {
					account: owner.clone(),
					payload: sign_payload_data(),
				}),
			}),
			both.clone(),
		),
		(
			UserConfirmationReview::SignRaw(SignRawReview::Product {
				calling_product_id: None,
				request: HostSignRawRequest { account: owner.clone(), payload: raw_payload() },
				watermarked: true,
			}),
			vec!["owner.dot"],
		),
		(
			UserConfirmationReview::StatementStoreProductSign(StatementStoreProductSignReview {
				calling_product_id: Some(caller()),
				account: owner.clone(),
				payload: vec![],
			}),
			both.clone(),
		),
		(
			UserConfirmationReview::CreateTransaction(CreateTransactionReview::Product {
				calling_product_id: Some(caller()),
				payload: ProductAccountTxPayload {
					signer: owner.clone(),
					genesis_hash: [1; 32],
					call_data: vec![],
					extensions: vec![],
					tx_ext_version: 0,
				},
			}),
			both.clone(),
		),
		(
			UserConfirmationReview::AccountAlias(AccountAliasReview {
				calling_product_id: caller(),
				context: product_proof_context("owner.dot"),
				ring_location: ring_location_fixture(),
			}),
			both.clone(),
		),
		(
			UserConfirmationReview::CreateProof(CreateProofReview {
				calling_product_id: caller(),
				context: product_proof_context("owner.dot"),
				ring_location: ring_location_fixture(),
				message: vec![],
			}),
			both.clone(),
		),
		(
			UserConfirmationReview::IdentityDisclosure(IdentityDisclosureReview {
				product_id: caller(),
			}),
			vec!["caller.dot"],
		),
		(
			UserConfirmationReview::ResourceAllocation(ResourceAllocationReview {
				calling_product_id: caller(),
				resources: vec![],
			}),
			vec!["caller.dot"],
		),
		(
			UserConfirmationReview::AccountAccess(AccountAccessReview {
				requesting_product_id: caller(),
				target_product_id: ProductId::for_test("owner.dot"),
			}),
			both.clone(),
		),
		(
			UserConfirmationReview::SignVrf(SignVrfReview {
				calling_product_id: caller(),
				request: HostAccountSignVrfRequest {
					account: owner.clone(),
					transcript_label: vec![],
					items: vec![],
				},
			}),
			both.clone(),
		),
		(
			UserConfirmationReview::ProductSubtree(ProductSubtreeReview { product_id: caller() }),
			vec!["caller.dot"],
		),
		(
			UserConfirmationReview::SignPayload(SignPayloadReview::LegacyAccount {
				account: owner.clone(),
				request: Box::new(HostSignPayloadWithLegacyAccountRequest {
					signer: legacy_signer(),
					payload: sign_payload_data(),
				}),
			}),
			vec!["owner.dot"],
		),
		(
			UserConfirmationReview::SignRaw(SignRawReview::LegacyAccount {
				account: LegacySigningAccount::Product(owner.clone()),
				request: legacy_raw(),
				watermarked: true,
			}),
			vec!["owner.dot"],
		),
		(
			UserConfirmationReview::SignRaw(SignRawReview::LegacyAccount {
				account: LegacySigningAccount::Identity,
				request: legacy_raw(),
				watermarked: true,
			}),
			vec![],
		),
		(
			UserConfirmationReview::CreateTransaction(CreateTransactionReview::LegacyAccount {
				account: LegacySigningAccount::Product(owner),
				payload: legacy_transaction(),
			}),
			vec!["owner.dot"],
		),
		(
			UserConfirmationReview::CreateTransaction(CreateTransactionReview::LegacyAccount {
				account: LegacySigningAccount::Identity,
				payload: legacy_transaction(),
			}),
			vec![],
		),
		(
			UserConfirmationReview::NftPurseDrain(purse_drain(NftPurseOwner::Product(
				ProductId::for_test("owner.dot"),
			))),
			both,
		),
		(
			UserConfirmationReview::NftPurseDrain(purse_drain(NftPurseOwner::Root)),
			vec!["caller.dot"],
		),
		(
			UserConfirmationReview::Content(ContentReview {
				requester: ConfirmationRequester {
					product_id: ProductId::for_test("caller.dot"),
					brand: None,
				},
				origin: ConfirmationOrigin::ProductAccount(account_id("owner.dot", 0)),
				title: ConfirmationTitle::Call {
					pallet_name: "System".into(),
					call_name: "remark".into(),
				},
				blocks: vec![],
			}),
			vec!["caller.dot", "owner.dot"],
		),
	];

	for (mut review, expected) in reviews {
		let named: Vec<String> =
			review.products().into_iter().map(|product_id| product_id.to_string()).collect();
		assert_eq!(named, expected, "{review:?}");
	}
}

/// Every host titles a confirmation with the product asking. A paired host
/// relays signatures without naming the caller, so the product whose account
/// signs stands in for it; only the identity account leaves nothing to name.
#[test]
fn a_review_names_its_caller_or_else_the_signing_accounts_product() {
	use crate::test_support::{account_id, raw_payload};

	let sign_raw = |calling_product_id: Option<&str>| {
		UserConfirmationReview::SignRaw(SignRawReview::Product {
			calling_product_id: calling_product_id.map(ProductId::for_test),
			request: HostSignRawRequest {
				account: account_id("owner.dot", 0),
				payload: raw_payload(),
			},
			watermarked: true,
		})
	};
	let identity_raw = UserConfirmationReview::SignRaw(SignRawReview::LegacyAccount {
		account: LegacySigningAccount::Identity,
		request: HostSignRawWithLegacyAccountRequest {
			signer: "5LegacySigner".to_string(),
			payload: raw_payload(),
		},
		watermarked: true,
	});
	let access = UserConfirmationReview::AccountAccess(AccountAccessReview {
		requesting_product_id: ProductId::for_test("caller.dot"),
		target_product_id: ProductId::for_test("owner.dot"),
	});

	let asking: Vec<Option<String>> =
		[sign_raw(None), sign_raw(Some("caller.dot")), identity_raw, access]
			.iter()
			.map(|review| review.asking_product().map(|product_id| product_id.to_string()))
			.collect();

	assert_eq!(
		asking,
		[
			Some("owner.dot".to_string()),
			Some("caller.dot".to_string()),
			None,
			Some("caller.dot".to_string())
		]
	);
}

#[test]
fn stored_permission_settings_targets_use_the_explicit_query_network() {
	let request = StoredPermissionRequest::AccountAccess { target: "other".into() };
	for network in ["dot", "paseo", "testnet"] {
		let product = ProductId::from_name("app.settings", network).unwrap();
		assert_eq!(
			request.authorization_request(&product),
			Some(PermissionAuthorizationRequest::AccountAccess {
				target_product_id: ProductId::from_name("other", network).unwrap(),
			}),
		);
	}
	assert_eq!(request.authorization_request(&ProductId::for_test("localhost:3000")), None);
	assert_eq!(
		StoredPermissionRequest::AccountAccess { target: "../other".into() }
			.authorization_request(&ProductId::for_test("settings.dot")),
		None,
	);
}

#[test]
fn retired_remote_settings_payloads_cannot_become_current_requests() {
	let product = ProductId::for_test("settings.dot");
	let remote =
		RemotePermissionRequest { permission: RemotePermission::JamPeers { genesis: [7; 32] } };
	assert_eq!(
		StoredPermissionRequest::Remote(remote.clone()).authorization_request(&product),
		None
	);
	assert_eq!(
		StoredPermissionRequest::RemoteV2(remote.clone()).authorization_request(&product),
		Some(PermissionAuthorizationRequest::Remote(remote)),
	);
}
