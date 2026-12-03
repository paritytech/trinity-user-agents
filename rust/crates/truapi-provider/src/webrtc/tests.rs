use super::*;

use core::net::Ipv4Addr;
use futures::task::noop_waker_ref;

/// What the light client asked of the host, in order.
#[derive(Debug, PartialEq, Eq)]
enum Call {
	Dial(u32, WebRtcTarget),
	OpenOutSubstream(u32),
	Send(u32, u32, Vec<u8>),
	CloseSubstream(u32, u32),
	Close(u32),
}

/// A host that records each call and keeps the events of the last dial.
#[derive(Default)]
struct FakeDialer {
	certificate: Option<[u8; 32]>,
	/// The dialer methods that fail, by name.
	failing: Vec<&'static str>,
	calls: Mutex<Vec<Call>>,
	events: Mutex<Option<WebRtcConnectionEvents>>,
}

impl FakeDialer {
	fn with_certificate() -> Arc<Self> {
		Arc::new(FakeDialer { certificate: Some(CERTIFICATE), ..FakeDialer::default() })
	}

	fn take_calls(&self) -> Vec<Call> {
		std::mem::take(&mut *self.calls.lock().expect("fake dialer mutex poisoned"))
	}

	fn events(&self) -> WebRtcConnectionEvents {
		self.events
			.lock()
			.expect("fake dialer mutex poisoned")
			.clone()
			.expect("a dial reported its events")
	}

	fn failing(method: &'static str) -> Arc<Self> {
		Arc::new(FakeDialer {
			certificate: Some(CERTIFICATE),
			failing: vec![method],
			..FakeDialer::default()
		})
	}

	fn outcome(&self, method: &str) -> Result<(), WebRtcDialerError> {
		if self.failing.contains(&method) {
			Err(WebRtcDialerError::new(format!("{method} threw")))
		} else {
			Ok(())
		}
	}
}

impl WebRtcDialer for FakeDialer {
	fn local_certificate_sha256(&self) -> Option<[u8; 32]> {
		self.certificate
	}

	fn dial(
		&self,
		connection_id: u32,
		target: WebRtcTarget,
		events: WebRtcConnectionEvents,
	) -> Result<(), WebRtcDialerError> {
		self.calls
			.lock()
			.expect("fake dialer mutex poisoned")
			.push(Call::Dial(connection_id, target));
		*self.events.lock().expect("fake dialer mutex poisoned") = Some(events);
		self.outcome("dial")
	}

	fn open_out_substream(&self, connection_id: u32) -> Result<(), WebRtcDialerError> {
		self.calls
			.lock()
			.expect("fake dialer mutex poisoned")
			.push(Call::OpenOutSubstream(connection_id));
		self.outcome("open_out_substream")
	}

	fn send(
		&self,
		connection_id: u32,
		substream_id: u32,
		data: Vec<u8>,
	) -> Result<(), WebRtcDialerError> {
		self.calls.lock().expect("fake dialer mutex poisoned").push(Call::Send(
			connection_id,
			substream_id,
			data,
		));
		self.outcome("send")
	}

	fn close_substream(&self, connection_id: u32, substream_id: u32) {
		self.calls
			.lock()
			.expect("fake dialer mutex poisoned")
			.push(Call::CloseSubstream(connection_id, substream_id));
	}

	fn close(&self, connection_id: u32) {
		self.calls
			.lock()
			.expect("fake dialer mutex poisoned")
			.push(Call::Close(connection_id));
	}
}

const CERTIFICATE: [u8; 32] = [7; 32];

fn target() -> WebRtcTarget {
	WebRtcTarget {
		ip: IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
		port: 30333,
		remote_certificate_sha256: [9; 32],
	}
}

fn connect(dialer: &Arc<FakeDialer>) -> WebRtcConnection {
	let dialing = WebRtcDialing::new(Arc::clone(dialer) as Arc<dyn WebRtcDialer>);
	let (connection, certificate) = dialing.connect(target());
	assert_eq!(certificate, CERTIFICATE);
	connection
}

fn next_substream(
	connection: &WebRtcConnection,
) -> Poll<Option<(WebRtcSubstream, SubstreamDirection)>> {
	connection.poll_next_substream(&mut Context::from_waker(noop_waker_ref()))
}

fn opened_substream(
	connection: &WebRtcConnection,
	events: &WebRtcConnectionEvents,
) -> WebRtcSubstream {
	events.substream_opened(4, SubstreamDirection::Outbound);
	let Poll::Ready(Some((substream, _))) = next_substream(connection) else {
		panic!("the opened substream is yielded");
	};
	substream
}

fn read(substream: &mut WebRtcSubstream) -> Poll<io::Result<Vec<u8>>> {
	let mut buffer = [0; 64];
	Pin::new(substream)
		.poll_read(&mut Context::from_waker(noop_waker_ref()), &mut buffer)
		.map_ok(|count| buffer[..count].to_vec())
}

fn write(substream: &mut WebRtcSubstream, bytes: &[u8]) -> Poll<io::Result<usize>> {
	Pin::new(substream).poll_write(&mut Context::from_waker(noop_waker_ref()), bytes)
}

#[test]
fn a_dial_hands_the_host_the_target_and_reports_the_host_certificate() {
	// Given
	let dialer = FakeDialer::with_certificate();

	// When
	let _connection = connect(&dialer);

	// Then
	assert_eq!(dialer.take_calls(), vec![Call::Dial(0, target())]);
}

#[test]
fn a_dial_while_the_host_cannot_dial_ends_at_once_without_reaching_the_host() {
	// Given
	let dialer = Arc::new(FakeDialer::default());
	let dialing = WebRtcDialing::new(Arc::clone(&dialer) as Arc<dyn WebRtcDialer>);

	// When
	let (connection, _) = dialing.connect(target());
	let next = next_substream(&connection);
	drop(connection);

	// Then
	assert!(matches!(next, Poll::Ready(None)));
	assert_eq!(dialer.take_calls(), vec![]);
}

#[test]
fn the_light_client_can_dial_only_while_the_host_has_a_certificate() {
	// Given
	let with_certificate = WebRtcDialing::new(FakeDialer::with_certificate());
	let without_certificate = WebRtcDialing::new(Arc::new(FakeDialer::default()));

	// When
	let dialable = (with_certificate.can_dial(), without_certificate.can_dial());

	// Then
	assert_eq!(dialable, (true, false));
}

#[test]
fn a_substream_the_host_opens_is_yielded_once_with_its_direction() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	assert!(next_substream(&connection).is_pending());

	// When
	dialer.events().substream_opened(3, SubstreamDirection::Inbound);

	// Then
	assert!(matches!(
		next_substream(&connection),
		Poll::Ready(Some((_, SubstreamDirection::Inbound)))
	));
	assert!(next_substream(&connection).is_pending());
}

#[test]
fn bytes_the_host_receives_are_read_in_order() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	let events = dialer.events();
	let mut substream = opened_substream(&connection, &events);

	// When
	events.data(4, b"ab");
	events.data(4, b"cd");

	// Then
	assert_eq!(read(&mut substream).map(Result::unwrap), Poll::Ready(b"abcd".to_vec()));
	assert!(read(&mut substream).is_pending());
}

#[test]
fn a_write_waits_until_the_host_gives_the_substream_room() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	let events = dialer.events();
	let mut substream = opened_substream(&connection, &events);
	assert!(write(&mut substream, &[1, 0xaa]).is_pending());

	// When
	events.writable(4, 2);
	let written = write(&mut substream, &[1, 0xaa]);

	// Then
	assert!(matches!(written, Poll::Ready(Ok(2))));
	assert!(write(&mut substream, &[1, 0xbb]).is_pending());
}

#[test]
fn each_whole_frame_goes_out_as_one_message_and_a_partial_one_waits_for_its_rest() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	let events = dialer.events();
	let mut substream = opened_substream(&connection, &events);
	events.writable(4, 1024);
	dialer.take_calls();

	// When
	let first = write(&mut substream, &[1, 0xaa, 2, 0xbb, 0xcc, 3, 0xdd]);
	let calls_after_first = dialer.take_calls();
	let second = write(&mut substream, &[0xee, 0xff]);

	// Then
	assert!(matches!((first, second), (Poll::Ready(Ok(7)), Poll::Ready(Ok(2)))));
	assert_eq!(
		calls_after_first,
		vec![Call::Send(0, 4, vec![1, 0xaa]), Call::Send(0, 4, vec![2, 0xbb, 0xcc])]
	);
	assert_eq!(dialer.take_calls(), vec![Call::Send(0, 4, vec![3, 0xdd, 0xee, 0xff])]);
}

#[test]
fn a_frame_with_a_multi_byte_length_goes_out_whole() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	let events = dialer.events();
	let mut substream = opened_substream(&connection, &events);
	events.writable(4, 1024);
	dialer.take_calls();
	let frame = [&[0x80, 0x01][..], &[0x55; 128]].concat();

	// When
	let written = write(&mut substream, &frame);

	// Then
	assert!(matches!(written, Poll::Ready(Ok(130))));
	assert_eq!(dialer.take_calls(), vec![Call::Send(0, 4, frame)]);
}

#[test]
fn a_substream_reset_by_the_host_fails_reads_and_writes_and_is_not_closed_again() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	let events = dialer.events();
	let mut substream = opened_substream(&connection, &events);
	events.writable(4, 1024);
	dialer.take_calls();

	// When
	events.substream_reset(4);
	let read_result = read(&mut substream);
	let write_result = write(&mut substream, &[1, 0xaa]);
	drop(substream);

	// Then
	assert!(matches!(read_result, Poll::Ready(Err(_))));
	assert!(matches!(write_result, Poll::Ready(Err(_))));
	assert_eq!(dialer.take_calls(), vec![]);
}

#[test]
fn a_connection_reset_by_the_host_ends_its_substreams_and_is_not_closed_again() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	let events = dialer.events();
	let mut substream = opened_substream(&connection, &events);
	dialer.take_calls();

	// When
	events.connection_reset();
	let next = next_substream(&connection);
	let read_result = read(&mut substream);
	drop(substream);
	drop(connection);

	// Then
	assert!(matches!(next, Poll::Ready(None)));
	assert!(matches!(read_result, Poll::Ready(Err(_))));
	assert_eq!(dialer.take_calls(), vec![]);
}

#[test]
fn the_light_client_closes_what_it_drops_and_asks_for_outbound_substreams() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	let events = dialer.events();
	let substream = opened_substream(&connection, &events);
	dialer.take_calls();

	// When
	connection.open_out_substream();
	drop(substream);
	drop(connection);

	// Then
	assert_eq!(
		dialer.take_calls(),
		vec![Call::OpenOutSubstream(0), Call::CloseSubstream(0, 4), Call::Close(0)]
	);
}

#[test]
fn events_after_the_light_client_dropped_the_connection_are_ignored() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	let events = dialer.events();
	drop(connection);

	// When
	events.substream_opened(1, SubstreamDirection::Inbound);
	events.data(1, b"late");
	events.connection_reset();

	// Then
	assert_eq!(dialer.take_calls(), vec![Call::Dial(0, target()), Call::Close(0)]);
}

#[test]
fn each_connection_gets_its_own_id() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let dialing = WebRtcDialing::new(Arc::clone(&dialer) as Arc<dyn WebRtcDialer>);

	// When
	let _first = dialing.connect(target());
	let _second = dialing.connect(target());

	// Then
	assert_eq!(dialer.take_calls(), vec![Call::Dial(0, target()), Call::Dial(1, target())]);
}

#[test]
fn bytes_that_arrived_before_a_reset_are_read_before_the_reset_is_reported() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	let events = dialer.events();
	let mut substream = opened_substream(&connection, &events);
	events.data(4, b"last");
	events.substream_reset(4);

	// When
	let first = read(&mut substream);
	let second = read(&mut substream);

	// Then
	assert_eq!(first.map(Result::unwrap), Poll::Ready(b"last".to_vec()));
	assert!(matches!(second, Poll::Ready(Err(_))));
}

#[test]
fn a_write_after_a_reset_waits_until_the_bytes_before_it_are_read() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	let events = dialer.events();
	let mut substream = opened_substream(&connection, &events);
	events.writable(4, 1024);
	events.data(4, b"last");
	events.substream_reset(4);
	dialer.take_calls();

	// When
	let early_write = write(&mut substream, &[1, 0xaa]);
	let first_read = read(&mut substream);
	let late_write = write(&mut substream, &[1, 0xbb]);

	// Then
	assert!(matches!(early_write, Poll::Ready(Ok(2))));
	assert_eq!(first_read.map(Result::unwrap), Poll::Ready(b"last".to_vec()));
	assert!(matches!(late_write, Poll::Ready(Err(_))));
	assert_eq!(dialer.take_calls(), vec![]);
}

#[test]
fn a_substream_id_the_host_reports_twice_keeps_the_first_substream() {
	// Given
	let dialer = FakeDialer::with_certificate();
	let connection = connect(&dialer);
	let events = dialer.events();
	let mut substream = opened_substream(&connection, &events);
	events.data(4, b"kept");

	// When
	events.substream_opened(4, SubstreamDirection::Inbound);

	// Then
	assert!(next_substream(&connection).is_pending());
	assert_eq!(read(&mut substream).map(Result::unwrap), Poll::Ready(b"kept".to_vec()));
}

#[test]
fn a_dial_the_host_fails_to_start_ends_the_connection_and_is_closed() {
	// Given
	let dialer = FakeDialer::failing("dial");
	let dialing = WebRtcDialing::new(Arc::clone(&dialer) as Arc<dyn WebRtcDialer>);

	// When
	let (connection, _) = dialing.connect(target());
	let next = next_substream(&connection);
	drop(connection);

	// Then
	assert!(matches!(next, Poll::Ready(None)));
	assert_eq!(dialer.take_calls(), vec![Call::Dial(0, target()), Call::Close(0)]);
}

#[test]
fn an_outbound_substream_the_host_fails_to_open_ends_the_connection_and_is_closed() {
	// Given
	let dialer = FakeDialer::failing("open_out_substream");
	let connection = connect(&dialer);
	dialer.take_calls();

	// When
	connection.open_out_substream();
	let next = next_substream(&connection);
	drop(connection);

	// Then
	assert!(matches!(next, Poll::Ready(None)));
	assert_eq!(dialer.take_calls(), vec![Call::OpenOutSubstream(0), Call::Close(0)]);
}

#[test]
fn a_frame_the_host_fails_to_send_fails_the_write_and_ends_the_connection() {
	// Given
	let dialer = FakeDialer::failing("send");
	let connection = connect(&dialer);
	let events = dialer.events();
	let mut substream = opened_substream(&connection, &events);
	events.writable(4, 1024);
	dialer.take_calls();

	// When
	let written = write(&mut substream, &[1, 0xaa]);
	let next = next_substream(&connection);

	// Then
	assert!(matches!(written, Poll::Ready(Err(_))));
	assert!(matches!(next, Poll::Ready(None)));
	assert_eq!(dialer.take_calls(), vec![Call::Send(0, 4, vec![1, 0xaa]), Call::Close(0)]);
}
