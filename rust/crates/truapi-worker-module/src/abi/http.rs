//! How a request and its outcome cross between the module and its host, as bytes.
//!
//! Every length is a little-endian `u32`, a string is its length and its UTF-8 bytes,
//! and a body is whatever follows the fields before it.

use truapi_worker_guest::{HttpRequest, HttpResponse};

/// The first byte of an outcome that is a failure, followed by its reason.
const FAILED: u8 = 0;
/// The first byte of an outcome that is a response.
const ANSWERED: u8 = 1;

/// `request` as the module passes it to the import `start_request`.
pub fn encode_request(request: &HttpRequest) -> Vec<u8> {
	let mut bytes = Vec::new();
	put_text(&mut bytes, &request.method);
	put_text(&mut bytes, &request.url);
	put_headers(&mut bytes, &request.headers);
	bytes.extend_from_slice(&request.body);
	bytes
}

/// The request in `bytes`, or `None` when they are not one.
pub fn decode_request(bytes: &[u8]) -> Option<HttpRequest> {
	let mut rest = bytes;
	let method = take_text(&mut rest)?;
	let url = take_text(&mut rest)?;
	let headers = take_headers(&mut rest)?;
	Some(HttpRequest { method, url, headers, body: rest.to_vec() })
}

/// `outcome` as the host passes it to the export `guest_complete_request`.
pub fn encode_outcome(outcome: &Result<HttpResponse, String>) -> Vec<u8> {
	let mut bytes = Vec::new();
	match outcome {
		Err(reason) => {
			bytes.push(FAILED);
			bytes.extend_from_slice(reason.as_bytes());
		},
		Ok(response) => {
			bytes.push(ANSWERED);
			bytes.extend_from_slice(&response.status.to_le_bytes());
			put_text(&mut bytes, &response.status_text);
			put_text(&mut bytes, &response.url);
			put_headers(&mut bytes, &response.headers);
			bytes.extend_from_slice(&response.body);
		},
	}
	bytes
}

/// The outcome in `bytes`, or `None` when they are not one.
pub fn decode_outcome(bytes: &[u8]) -> Option<Result<HttpResponse, String>> {
	let (tag, mut rest) = bytes.split_first()?;
	match *tag {
		FAILED => Some(Err(String::from_utf8(rest.to_vec()).ok()?)),
		ANSWERED => {
			let status = u16::from_le_bytes(take(&mut rest, 2)?.try_into().ok()?);
			let status_text = take_text(&mut rest)?;
			let url = take_text(&mut rest)?;
			let headers = take_headers(&mut rest)?;
			Some(Ok(HttpResponse { status, status_text, headers, body: rest.to_vec(), url }))
		},
		_ => None,
	}
}

/// A length too large for the format is written as the largest one, which the reader
/// then finds no bytes for and refuses.
fn put_len(bytes: &mut Vec<u8>, len: usize) {
	bytes.extend_from_slice(&u32::try_from(len).unwrap_or(u32::MAX).to_le_bytes());
}

fn put_text(bytes: &mut Vec<u8>, text: &str) {
	put_len(bytes, text.len());
	bytes.extend_from_slice(text.as_bytes());
}

fn put_headers(bytes: &mut Vec<u8>, headers: &[(String, String)]) {
	put_len(bytes, headers.len());
	for (name, value) in headers {
		put_text(bytes, name);
		put_text(bytes, value);
	}
}

fn take<'a>(rest: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
	let (taken, after) = rest.split_at_checked(len)?;
	*rest = after;
	Some(taken)
}

fn take_len(rest: &mut &[u8]) -> Option<usize> {
	let len = u32::from_le_bytes(take(rest, 4)?.try_into().ok()?);
	usize::try_from(len).ok()
}

fn take_text(rest: &mut &[u8]) -> Option<String> {
	let len = take_len(rest)?;
	String::from_utf8(take(rest, len)?.to_vec()).ok()
}

fn take_headers(rest: &mut &[u8]) -> Option<Vec<(String, String)>> {
	let count = take_len(rest)?;
	// Each header takes at least its two lengths, which bounds what a count may claim.
	if count > rest.len() / 8 {
		return None;
	}
	(0..count).map(|_| Some((take_text(rest)?, take_text(rest)?))).collect()
}

#[cfg(test)]
mod tests;
