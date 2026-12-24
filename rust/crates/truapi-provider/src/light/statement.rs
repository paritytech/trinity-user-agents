//! Allowance admission before smoldot queues a statement for gossip.
//!
//! Storage reads are pinned to smoldot's verified best head, matching the node's
//! admission rule. A missing proof is uncertainty, not an absent allowance.

use std::collections::HashMap;
#[cfg(not(target_arch = "wasm32"))]
use std::time::SystemTime;
#[cfg(target_arch = "wasm32")]
use web_time::SystemTime;

use futures::channel::oneshot;
use serde_json::{Value, json};
use smoldot::{
	json_rpc::methods::{MethodCall, parse_jsonrpc_client_to_server},
	network::codec::{MAX_STATEMENT_SIZE, Proof, decode_statement, statement_hash},
};

const CLIENT_ID_PREFIX: &str = "client:";
const CHECK_ID_PREFIX: &str = "allowance:";

/// Field the light client adds to a `statement_submit` result it answers
/// `new` or `known`: the statement was queued for gossip and no Statement
/// Store confirmed holding it. A remote node's result has no such field.
const RETENTION_FIELD: &str = "retention";
/// Value of [`RETENTION_FIELD`].
const RETENTION_UNVERIFIED: &str = "unverified";

/// A frame to send to smoldot or return to the consumer.
pub enum Action {
	/// Continue a private check or hand a permitted request to smoldot.
	Forward(String),
	/// Deliver a final outcome to the consumer.
	Reply(String),
	/// Discard a late private reply whose deadline already elapsed.
	Ignore,
}

/// How far a submission is through admission.
enum Stage {
	/// Waiting for the best block hash, to read this allowance key at it.
	Head { key: String },
	/// Waiting for the allowance at that block.
	Allowance,
	/// Handed to smoldot for gossip, waiting for its answer.
	Broadcast,
}

struct Check {
	request: Value,
	stage: Stage,
	data_len: usize,
	/// Dropped to cancel the deadline, which bounds the allowance read only.
	cancel: Option<oneshot::Sender<()>>,
}

/// Pending submissions, bounded by the connection's undelivered-frame budget.
#[derive(Default)]
pub struct Admission {
	next_id: u64,
	pending: HashMap<u64, Check>,
}

impl Admission {
	/// Whether a response may carry one of this connection's private ids.
	///
	/// Ordinary subscription pages pass through without JSON decoding or locks.
	pub fn needs_inspection(frame: &str) -> bool {
		frame.contains("\"allowance:") || frame.contains("\"client:")
	}

	/// Whether a request may be a submission or carry an id to escape.
	///
	/// Every other request is forwarded without JSON decoding, which runs under
	/// the lock all connections share. A request with a backslash is decoded,
	/// since an escape can spell an id that has to be escaped.
	fn needs_parsing(request: &str) -> bool {
		request.contains("statement_submit") ||
			request.contains(CLIENT_ID_PREFIX) ||
			request.contains(CHECK_ID_PREFIX) ||
			request.contains('\\')
	}

	/// Namespace consumer ids so private storage replies cannot collide with them.
	/// A new check also supplies a cancellation receiver for its deadline.
	pub fn request(&mut self, request: String) -> (Action, Option<(u64, oneshot::Receiver<()>)>) {
		if !Self::needs_parsing(&request) {
			return (Action::Forward(request), None);
		}
		let Ok(mut value) = serde_json::from_str::<Value>(&request) else {
			return (Action::Forward(request), None);
		};
		let escaped = value["id"]
			.as_str()
			.is_some_and(|id| id.starts_with(CLIENT_ID_PREFIX) || id.starts_with(CHECK_ID_PREFIX));
		if escaped {
			value["id"] = Value::String(format!("{CLIENT_ID_PREFIX}{}", value["id"]));
		}
		let request = if escaped { value.to_string() } else { request };
		if value["method"] != "statement_submit" {
			return (Action::Forward(request), None);
		}
		let Ok((_, MethodCall::statement_submit { encoded })) =
			parse_jsonrpc_client_to_server(&request)
		else {
			return (Action::Forward(request), None);
		};
		let Ok(statement) = decode_statement(&encoded.0) else {
			return (Action::Forward(request), None);
		};
		// Let smoldot answer locally invalid statements before asking for capacity.
		// It repeats these checks after the proof read, so expiry cannot race admission.
		// A clock set before the epoch cannot judge expiry, which is left to smoldot.
		let Ok(now) = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH) else {
			return (Action::Forward(request), None);
		};
		if now.as_secs() >= statement.expiry >> 32 || encoded.0.len() > MAX_STATEMENT_SIZE {
			return (Action::Forward(request), None);
		}
		let signer = match statement.proof {
			Some(Proof::Sr25519 { signer, .. } | Proof::Ed25519 { signer, .. }) => signer,
			Some(Proof::Secp256k1Ecdsa { signer, .. }) => statement_hash(&signer),
			None => return (Action::Forward(request), None),
		};
		let id = self.next_id;
		self.next_id += 1;
		let (cancel, cancelled) = oneshot::channel();
		let key = format!("0x{}{}", hex::encode(b":statement_allowance:"), hex::encode(signer));
		self.pending.insert(
			id,
			Check {
				request: value,
				stage: Stage::Head { key },
				data_len: statement.data.as_ref().map_or(0, Vec::len),
				cancel: Some(cancel),
			},
		);
		(Action::Forward(rpc(id, "chain_getBlockHash", json!([]))), Some((id, cancelled)))
	}

	/// Consume a private storage reply or restore a consumer's original id.
	pub fn response(&mut self, frame: String) -> Action {
		let Ok(mut value) = serde_json::from_str::<Value>(&frame) else {
			return Action::Reply(frame);
		};
		let Some(id) = value["id"].as_str() else {
			return Action::Reply(frame);
		};
		if let Some(original) = id.strip_prefix(CLIENT_ID_PREFIX) {
			if let Ok(original) = serde_json::from_str(original) {
				value["id"] = original;
			}
			return Action::Reply(value.to_string());
		}
		let Some(id) = id.strip_prefix(CHECK_ID_PREFIX).and_then(|id| id.parse::<u64>().ok())
		else {
			return Action::Reply(frame);
		};
		let Some(mut check) = self.pending.remove(&id) else {
			return Action::Ignore;
		};
		// A check waiting for the head waits for the allowance next.
		match core::mem::replace(&mut check.stage, Stage::Allowance) {
			Stage::Head { key } => {
				let Some(hash) = value.get("result").and_then(Value::as_str).filter(|hash| {
					hash.strip_prefix("0x").is_some_and(|hex| {
						hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())
					})
				}) else {
					return reply(&check.request, unknown());
				};
				let request = rpc(id, "state_getStorage", json!([key, hash]));
				self.pending.insert(id, check);
				Action::Forward(request)
			},
			Stage::Allowance => {
				if let Err(result) = allowance(value.get("result"), check.data_len) {
					return reply(&check.request, result);
				}
				// Sent under the private id, so smoldot's answer comes back here.
				let mut request = check.request.clone();
				request["id"] = Value::String(format!("{CHECK_ID_PREFIX}{id}"));
				check.stage = Stage::Broadcast;
				check.cancel = None;
				self.pending.insert(id, check);
				Action::Forward(request.to_string())
			},
			Stage::Broadcast => {
				let Some(original) = consumer_id(&check.request) else {
					return Action::Ignore;
				};
				value["id"] = original;
				// smoldot answers once the statement is queued for its peers, which
				// is no store's verdict.
				if matches!(value["result"]["status"].as_str(), Some("new" | "known")) {
					value["result"][RETENTION_FIELD] =
						Value::String(RETENTION_UNVERIFIED.to_owned());
				}
				Action::Reply(value.to_string())
			},
		}
	}

	/// The consumer's request behind one smoldot refused, ending its check.
	///
	/// A refused private request stands for the submission it was checking, and
	/// a refused escaped request gets its own id back, so the refusal is
	/// answered under the id the consumer sent. `None` when the private request
	/// belongs to no pending check, which owes the consumer nothing.
	pub fn refused(&mut self, request: &str) -> Option<String> {
		let Ok(mut value) = serde_json::from_str::<Value>(request) else {
			return Some(request.to_owned());
		};
		let check = value["id"]
			.as_str()
			.and_then(|id| id.strip_prefix(CHECK_ID_PREFIX))
			.map(|id| id.parse::<u64>().ok().and_then(|id| self.pending.remove(&id)));
		match check {
			Some(Some(check)) => value = check.request,
			Some(None) => return None,
			None => {},
		}
		if let Some(id) = consumer_id(&value) {
			value["id"] = id;
		}
		Some(value.to_string())
	}

	/// Fail a check without broadcasting when verified storage did not answer.
	/// A statement already handed to smoldot keeps waiting for its answer.
	pub fn expire(&mut self, id: u64) -> Action {
		if matches!(self.pending.get(&id), Some(Check { stage: Stage::Broadcast, .. })) {
			return Action::Ignore;
		}
		match self.pending.remove(&id) {
			Some(check) => reply(&check.request, unknown()),
			None => Action::Ignore,
		}
	}
}

/// The id the consumer sent `request` with, if it sent one.
fn consumer_id(request: &Value) -> Option<Value> {
	let id = request.get("id")?;
	let escaped = id
		.as_str()
		.and_then(|id| id.strip_prefix(CLIENT_ID_PREFIX))
		.and_then(|id| serde_json::from_str::<Value>(id).ok());
	Some(escaped.unwrap_or_else(|| id.clone()))
}

fn rpc(id: u64, method: &str, params: Value) -> String {
	json!({"jsonrpc": "2.0", "id": format!("{CHECK_ID_PREFIX}{id}"), "method": method, "params": params}).to_string()
}

fn unknown() -> Value {
	json!({"status": "unknown", "reason": "allowanceUnavailable"})
}

fn reply(request: &Value, result: Value) -> Action {
	let Some(id) = consumer_id(request) else {
		return Action::Ignore;
	};
	Action::Reply(json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string())
}

fn allowance(result: Option<&Value>, data_len: usize) -> Result<(), Value> {
	let no_allowance = || json!({"status": "rejected", "reason": "noAllowance"});
	let Some(result) = result else {
		return Err(unknown());
	};
	if result.is_null() {
		return Err(no_allowance());
	}
	// The count and size lead the value. Bytes after them are fields this check
	// does not read, so a longer value is still an allowance.
	let Some(bytes) = result
		.as_str()
		.and_then(|s| s.strip_prefix("0x"))
		.and_then(|encoded| hex::decode(encoded).ok())
		.filter(|bytes| bytes.len() >= 8)
	else {
		return Err(unknown());
	};
	let max_count = u32::from_le_bytes(bytes[..4].try_into().expect("four bytes"));
	let max_size = u32::from_le_bytes(bytes[4..8].try_into().expect("four bytes"));
	if max_count == 0 || max_size == 0 {
		return Err(no_allowance());
	}
	if u64::try_from(data_len).expect("statement length fits u64") > u64::from(max_size) {
		return Err(
			json!({"status": "rejected", "reason": "dataTooLarge", "submitted_size": data_len, "available_size": max_size}),
		);
	}
	Ok(())
}

#[cfg(test)]
mod tests;
