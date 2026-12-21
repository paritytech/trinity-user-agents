use truapi_worker_guest::{HttpRequest, HttpResponse};

use super::*;

fn request() -> HttpRequest {
	HttpRequest {
		method: "POST".to_string(),
		url: "https://example.com/é?q=1".to_string(),
		headers: vec![("a".to_string(), String::new()), ("b".to_string(), "two words".to_string())],
		body: vec![0, 255, 7],
	}
}

fn response() -> HttpResponse {
	HttpResponse {
		status: 404,
		status_text: "Not Found".to_string(),
		headers: vec![("content-type".to_string(), "text/plain".to_string())],
		body: b"missing".to_vec(),
		url: "https://example.com/".to_string(),
	}
}

/// The two sides are built separately, the module for wasm and its host natively, so
/// what one writes the other must read back unchanged.
#[test]
fn a_request_and_each_outcome_survive_the_crossing() {
	let empty = HttpRequest { headers: Vec::new(), body: Vec::new(), ..request() };
	let failed = Err("unreachable".to_string());

	assert_eq!(
		(
			decode_request(&encode_request(&request())),
			decode_request(&encode_request(&empty)),
			decode_outcome(&encode_outcome(&Ok(response()))),
			decode_outcome(&encode_outcome(&failed)),
		),
		(Some(request()), Some(empty), Some(Ok(response())), Some(failed))
	);
}

/// The host decodes bytes a script's engine wrote, and a faulty engine may write
/// anything. Every prefix of a request must be refused or read as a request, and never
/// make the host allocate for a count the bytes cannot back.
#[test]
fn bytes_that_are_not_a_request_are_refused() {
	let whole = encode_request(&request());
	let fields = whole.len() - request().body.len();
	let cut_inside_the_fields = (0..fields).filter(|len| decode_request(&whole[..*len]).is_some());
	let huge_count = [0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255];

	assert_eq!(
		(
			cut_inside_the_fields.collect::<Vec<_>>(),
			decode_request(&huge_count),
			decode_outcome(&[]),
			decode_outcome(&[9]),
			decode_outcome(&[1, 200]),
		),
		(Vec::new(), None, None, None, None)
	);
}
