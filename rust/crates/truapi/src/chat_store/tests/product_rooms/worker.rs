//! A managed Worker without a room registration, over the host's wire dispatcher.

use std::sync::{Arc, mpsc};

use parity_scale_codec::{Decode, Encode};
use truapi::{
	CallError, WIRE_CODEC_VERSION,
	latest::{
		ChatRoomRegistrationStatus, ChatUserAction, HostHandshakeRequest, HostPlatform,
		ProductChatMessagesQueryResponse, ProductChatUserActionRequest,
		ProductChatUserActionResponse,
	},
	versioned::{chat, system},
};

use super::{
	PRODUCT_SOURCE, ProductRoomKey, ROOM, Screen, finish, open_product_room, open_store,
	product_ctx, room, room_request,
};
use crate::{
	FrameSink, HostRuntime, ProductRuntime, SigningHost, SigningHostConfig, Spawner, WorkerAttempt,
	WorkerOpenError, WorkerTransport,
	frame::{
		MESSAGE_TYPE_RECEIVE, MESSAGE_TYPE_REQUEST, MESSAGE_TYPE_RESPONSE, MESSAGE_TYPE_START,
		Payload, ProtocolMessage,
	},
	generated::wire_table::{
		CHAT_CREATE_ROOM, CHAT_MESSAGES_QUERY, CHAT_USER_ACTION, SYSTEM_HANDSHAKE,
	},
	host_logic::root_entropy::RootEntropy,
	platform::{ExecutableKind, HostInfo, PlatformInfo, ProductContext},
	test_support,
};

struct Transport;

impl WorkerTransport for Transport {
	fn close(&self) {}
}

struct Calls(mpsc::Sender<ProtocolMessage>);

impl FrameSink for Calls {
	fn emit_frame(&self, frame: Vec<u8>) {
		let message = ProtocolMessage::decode(&mut frame.as_slice()).unwrap();
		if message.payload.trait_id == CHAT_USER_ACTION.trait_id &&
			(message.payload.message_type == MESSAGE_TYPE_START ||
				message.payload.message_type == MESSAGE_TYPE_RESPONSE)
		{
			self.0.send(message).unwrap();
		}
	}
}

fn handshake(socket: &ProductRuntime, codec_version: u8) {
	let request: system::HostHandshakeRequest = HostHandshakeRequest { codec_version }.into();
	let frame = ProtocolMessage {
		request_id: "handshake".into(),
		payload: Payload {
			trait_id: SYSTEM_HANDSHAKE.trait_id,
			method_id: SYSTEM_HANDSHAKE.method_id,
			message_type: MESSAGE_TYPE_REQUEST,
			value: request.encode(),
		},
	};
	finish(socket.receive_frame(frame.encode())).unwrap();
}

fn answer(socket: &ProductRuntime, mut call: ProtocolMessage, value: impl Encode) {
	call.payload.message_type = MESSAGE_TYPE_RECEIVE;
	call.payload.value = value.encode();
	finish(socket.receive_frame(call.encode())).unwrap();
}

fn declare(socket: &ProductRuntime, calls: &mpsc::Receiver<ProtocolMessage>) -> String {
	let frame = ProtocolMessage {
		request_id: "declare".into(),
		payload: Payload {
			trait_id: CHAT_CREATE_ROOM.trait_id,
			method_id: CHAT_CREATE_ROOM.method_id,
			message_type: MESSAGE_TYPE_REQUEST,
			value: chat::HostChatCreateRoomRequest::V2(room_request(ROOM, PRODUCT_SOURCE)).encode(),
		},
	};
	finish(socket.receive_frame(frame.encode())).unwrap();
	let answer = calls.recv_timeout(test_support::ANSWER_WAIT).unwrap();
	assert_eq!(answer.request_id, "declare");
	let response: Result<
		chat::HostChatCreateRoomResponse,
		CallError<chat::HostChatCreateRoomError>,
	> = Decode::decode(&mut answer.payload.value.as_slice()).unwrap();
	let Ok(chat::HostChatCreateRoomResponse::V2(created)) = response else {
		panic!("the native store accepts a product room: {response:?}");
	};
	assert_eq!(created.status, ChatRoomRegistrationStatus::New);
	created.room_id
}

#[test]
fn only_ready_sockets_take_product_room_calls_and_disconnect_never_replays_an_action() {
	let (_dir, _path, store) = open_store();
	let ctx = product_ctx("example.dot");
	let store = Arc::new(store);
	let config = SigningHostConfig::new(
		HostInfo {
			name: "Host".into(),
			icon: None,
			version: None,
			platform: HostPlatform::Unknown,
		},
		PlatformInfo::default(),
		test_support::dot_test_stack(),
	)
	.unwrap();
	let host = HostRuntime::<SigningHost>::with_chat_platform(
		test_support::stub_platform(),
		config,
		Spawner::for_test(),
		Some(store.clone()),
	);
	finish(host.activate_local_session(RootEntropy::new([7; 32]))).unwrap();
	assert!(host.chat_user_actions().install(store.clone()), "the host takes the store");
	let (send, starts) = mpsc::channel::<Arc<WorkerAttempt>>();
	assert!(host.workers().install_engine(Arc::new(send)), "the host takes the engine");
	let (send, standalone_calls) = mpsc::channel();
	let standalone = host.product_runtime(
		ProductContext::new_with_execution(ctx.product_id.clone(), ExecutableKind::Worker),
		Arc::new(Calls(send)),
	);
	handshake(&standalone, WIRE_CODEC_VERSION);
	let room_id = declare(&standalone, &standalone_calls);
	let declared = room(&store, &ctx, &room_id).unwrap();
	assert_eq!(declared.config, PRODUCT_SOURCE);
	let generation = declared.config_generation;
	let _claim = host.hold_worker(&ctx.product_id).unwrap();
	let attempt = starts.recv_timeout(test_support::ANSWER_WAIT).unwrap();
	let execution = host
		.workers()
		.open_execution::<_, WorkerOpenError>(&attempt, |execution| {
			Ok((execution.clone(), Arc::new(Transport)))
		})
		.unwrap();
	let connect = || {
		let (send, calls) = mpsc::channel();
		let socket = host.worker_product_runtime(&execution, Arc::new(Calls(send))).unwrap();
		(socket, calls)
	};
	let (first, first_calls) = connect();
	handshake(&first, WIRE_CODEC_VERSION);
	let screen = Arc::new(Screen::default());
	let declared_key =
		ProductRoomKey { product_id: ctx.product_id.clone(), room_id: room_id.clone() };
	let _room = finish(open_product_room(&store, declared_key, screen.clone())).unwrap();
	let page = standalone_calls.recv_timeout(test_support::ANSWER_WAIT).unwrap();
	assert_eq!(page.payload.method_id, CHAT_MESSAGES_QUERY.method_id);
	answer(
		&standalone,
		page,
		chat::ProductChatMessagesQueryResponse::V2(ProductChatMessagesQueryResponse {
			messages: Vec::new(),
			next: None,
		}),
	);
	test_support::wait_until(|| screen.ready(), "the standalone socket served the page");
	assert!(first_calls.try_recv().is_err(), "a managed socket still needs its module");
	assert!(attempt.module_started(), "the attached Worker has handshaken");
	standalone.dispose();

	let link = store.product_rooms().link().unwrap();
	let send = |id: &str| {
		link.user_action(
			&ctx.product_id,
			generation,
			ProductChatUserActionRequest {
				room_id: room_id.clone(),
				action: ChatUserAction::Seen { message_id: id.into() },
			},
		)
	};
	let acknowledge = |call| {
		answer(
			&first,
			call,
			chat::ProductChatUserActionResponse::V2(ProductChatUserActionResponse::Acknowledged),
		);
	};
	let (second, second_calls) = connect();
	handshake(&second, WIRE_CODEC_VERSION.wrapping_add(1));
	let before = send("before");
	acknowledge(first_calls.recv_timeout(test_support::ANSWER_WAIT).unwrap());
	assert_eq!(finish(before), Ok(ProductChatUserActionResponse::Acknowledged));
	assert!(second_calls.try_recv().is_err(), "a failed handshake takes no calls");

	handshake(&second, WIRE_CODEC_VERSION);
	let lost = send("lost");
	let call = second_calls.recv_timeout(test_support::ANSWER_WAIT).unwrap();
	assert_eq!(call.payload.method_id, CHAT_USER_ACTION.method_id);
	second.dispose();
	assert!(matches!(finish(lost), Err(CallError::HostFailure { .. })), "disconnect ends the call");

	let recovered = send("after");
	let call = first_calls.recv_timeout(test_support::ANSWER_WAIT).unwrap();
	let chat::ProductChatUserActionRequest::V2(request) =
		Decode::decode(&mut call.payload.value.as_slice()).unwrap();
	assert_eq!(request.action, ChatUserAction::Seen { message_id: "after".into() });
	acknowledge(call);
	assert_eq!(finish(recovered), Ok(ProductChatUserActionResponse::Acknowledged));
	assert!(first_calls.try_recv().is_err(), "the surviving socket did not replay the lost call");
}
