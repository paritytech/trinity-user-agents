//! The JS host's store of product room messages, for the core to decide feed
//! updates.
//!
//! A host serves it with two optional callbacks next to the generated ones:
//! `readChatFeed(product, roomId, read)` and `applyChatFeed(product, roomId,
//! apply)`. `roomId` is text. The other arguments and both results are
//! SCALE bytes. A host that passes neither keeps `updateChatFeed`.

use js_sys::{Function, Uint8Array};
use parity_scale_codec::Encode;
use send_wrapper::SendWrapper;
use truapi::latest::GenericError;
use wasm_bindgen::JsValue;

use crate::{
	host_logic::chat_rooms::{
		ChatFeedApply, ChatFeedApplyOutcome, ChatFeedRead, ChatFeedRoomSnapshot,
	},
	platform::{ChatFeedStorage, ProductContext},
};

/// [`ChatFeedStorage`] over the host's `readChatFeed` and `applyChatFeed`.
pub struct WasmChatFeedStorage {
	read: SendWrapper<Function>,
	apply: SendWrapper<Function>,
	record_noops: bool,
}

impl WasmChatFeedStorage {
	/// Read the optional feed store from the host callbacks.
	///
	/// A host must supply both functions or neither. `recordChatFeedNoOps`
	/// defaults to false. A store that sets it receives `applyChatFeed` even
	/// for accepted updates that leave the message unchanged.
	pub fn from_callbacks(callbacks: &JsValue) -> Result<Option<Self>, JsValue> {
		let read = super::get_optional_function(callbacks, "readChatFeed")?;
		let apply = super::get_optional_function(callbacks, "applyChatFeed")?;
		match (read, apply) {
			(None, None) => Ok(None),
			(Some(read), Some(apply)) => Ok(Some(Self {
				read: SendWrapper::new(read.bind0(callbacks)),
				apply: SendWrapper::new(apply.bind0(callbacks)),
				record_noops: super::get_optional_bool_at(
					callbacks,
					"recordChatFeedNoOps",
					"callbacks.recordChatFeedNoOps",
				)?
				.unwrap_or(false),
			})),
			(Some(_), None) | (None, Some(_)) => {
				Err(JsValue::from_str("supply readChatFeed and applyChatFeed together"))
			},
		}
	}
}

fn bytes(value: &impl Encode) -> JsValue {
	Uint8Array::from(value.encode().as_slice()).into()
}

#[async_trait::async_trait]
impl ChatFeedStorage for WasmChatFeedStorage {
	fn records_noop_updates(&self) -> bool {
		self.record_noops
	}

	async fn read_chat_feed(
		&self,
		product: &ProductContext,
		room_id: &str,
		read: ChatFeedRead,
	) -> Result<Option<ChatFeedRoomSnapshot>, GenericError> {
		let answer = super::invoke_bytes_return(
			&self.read,
			vec![bytes(product), JsValue::from_str(room_id), bytes(&read)],
		)
		.await
		.and_then(|answer| super::decode_bytes(answer, "readChatFeed response did not decode"));
		answer.map_err(|reason| GenericError { reason })
	}

	async fn apply_chat_feed(
		&self,
		product: &ProductContext,
		room_id: &str,
		apply: ChatFeedApply,
	) -> Result<ChatFeedApplyOutcome, GenericError> {
		let answer = super::invoke_bytes_return(
			&self.apply,
			vec![bytes(product), JsValue::from_str(room_id), bytes(&apply)],
		)
		.await
		.and_then(|answer| super::decode_bytes(answer, "applyChatFeed response did not decode"));
		answer.map_err(|reason| GenericError { reason })
	}
}
