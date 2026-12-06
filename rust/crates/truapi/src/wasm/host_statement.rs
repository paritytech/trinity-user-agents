use js_sys::{Array, Function, JSON, Object, Reflect, Uint8Array};
use serde_json::{Value, json};
use wasm_bindgen::{JsCast, prelude::*};

use super::{await_optional_promise, js_to_string};
use crate::{
	host_logic::statement_store::{
		HostStatement, HostStatementError, TopicFilter, decode_verified_statement_data,
		parse_new_statements_result, statement_topic_filter, statement_v2_expiry,
		submit_host_statement, validated_topic_filter,
	},
	latest,
};

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = r#"
/** A callback for the selected host-owned statement key. Sign exactly these fields. */
export type HostStatementSign = (payload: Uint8Array) => Uint8Array | Promise<Uint8Array>;
/** Send on the People chain that the host selected and already verified. Return the RPC result. */
export type HostStatementRequest = (method: "statement_submit", params: [string]) => unknown;
export type HostStatementSubmitResult =
  | {status: "new" | "known" | "knownExpired"}
  | {status: "rejected" | "invalid" | "internalError"; response: unknown}
  | {status: "failed"; code: "statement" | "transport" | "malformedResult"; reason: string};
export type VerifiedHostStatement = { data: Uint8Array; signer: Uint8Array; expiry: bigint | undefined };
export type HostStatementBatch = { statements: Uint8Array[]; remaining: bigint | undefined };
"#;

#[wasm_bindgen]
extern "C" {
	#[wasm_bindgen(typescript_type = "HostStatementSign")]
	pub type HostStatementSign;
	#[wasm_bindgen(typescript_type = "HostStatementRequest")]
	pub type HostStatementRequest;
	#[wasm_bindgen(typescript_type = "HostStatementSubmitResult")]
	pub type HostStatementSubmitResult;
	#[wasm_bindgen(typescript_type = "VerifiedHostStatement")]
	pub type VerifiedHostStatement;
	#[wasm_bindgen(typescript_type = "HostStatementBatch")]
	pub type HostStatementBatch;
}

/// A prepared host statement, independent of product permissions and session IDs.
#[wasm_bindgen(js_name = HostStatement)]
pub struct WasmHostStatement(HostStatement);

#[wasm_bindgen(js_class = HostStatement)]
impl WasmHostStatement {
	/// Build the fields; `topicsFlat` is at most four concatenated 32-byte topics.
	#[wasm_bindgen(constructor)]
	pub fn new(
		expiry: Option<u64>,
		topics_flat: &[u8],
		data: Option<Vec<u8>>,
		channel: Option<Vec<u8>>,
		decryption_key: Option<Vec<u8>>,
	) -> Result<WasmHostStatement, JsValue> {
		let topics = topics(topics_flat)?.to_vec();
		let channel = channel.as_deref().map(|value| fixed::<32>(value, "channel")).transpose()?;
		let decryption_key = decryption_key
			.as_deref()
			.map(|value| fixed::<32>(value, "decryption key"))
			.transpose()?;
		HostStatement::prepare(latest::Statement {
			proof: None,
			decryption_key,
			expiry,
			channel,
			topics,
			data,
		})
		.map(WasmHostStatement)
		.map_err(js_error)
	}

	/// Sign with a trusted callback and verify the signature before returning signed SCALE bytes.
	pub async fn sign(
		&self,
		public_key: &[u8],
		signer: HostStatementSign,
	) -> Result<Vec<u8>, JsValue> {
		let public_key = fixed::<32>(public_key, "signer public key")?;
		let sign = signer
			.dyn_ref::<Function>()
			.ok_or_else(|| JsValue::from_str("expected a signer callback"))?;
		self.0
			.sign(public_key, async |payload| {
				let returned = sign
					.call1(&JsValue::UNDEFINED, &Uint8Array::from(payload))
					.map_err(js_to_string)?;
				let result = await_optional_promise(returned).await?;
				let bytes = result
					.dyn_into::<Uint8Array>()
					.map_err(|_| "signer did not return bytes".to_string())?;
				if bytes.length() != 64 {
					return Err("signature must be 64 bytes".to_string());
				}
				let mut signature = [0; 64];
				bytes.copy_to(&mut signature);
				Ok(signature)
			})
			.await
			.map_err(js_error)
	}
}

/// Build a v2 expiry with a one-hour lifetime and the canonical priority epoch.
#[wasm_bindgen(js_name = hostStatementV2Expiry)]
pub fn host_statement_v2_expiry(now_secs: f64, priority: Option<f64>) -> Result<u64, JsValue> {
	let expiry = statement_v2_expiry(
		checked_u32(now_secs, "now_secs")?,
		priority.map(|value| checked_u32(value, "priority")).transpose()?,
	);
	expiry.ok_or_else(|| JsValue::from_str("expiry does not fit in a 32-bit Unix timestamp"))
}

/// Read data whose proof matches the expected statement signer.
#[wasm_bindgen(js_name = decodeVerifiedHostStatement)]
pub fn decode_verified_host_statement(
	statement: &[u8],
	expected_signer: &[u8],
) -> Result<VerifiedHostStatement, JsValue> {
	let expected_signer = fixed::<32>(expected_signer, "expected signer")?;
	let result =
		decode_verified_statement_data(statement, Some(expected_signer)).map_err(js_error)?;
	let verified = Object::new();
	put(&verified, "data", &Uint8Array::from(result.data.as_slice()))?;
	put(&verified, "signer", &Uint8Array::from(result.signer.as_slice()))?;
	put(&verified, "expiry", &result.expiry.map_or(JsValue::UNDEFINED, JsValue::from))?;
	Ok(verified.unchecked_into())
}

/// Submit bytes on the trusted host transport without using a product namespace.
#[wasm_bindgen(js_name = submitHostStatement)]
pub async fn wasm_submit_host_statement(
	statement: Vec<u8>,
	request: HostStatementRequest,
) -> Result<HostStatementSubmitResult, JsValue> {
	let request = request
		.dyn_ref::<Function>()
		.ok_or_else(|| JsValue::from_str("expected a request callback"))?;
	let result = submit_host_statement(&statement, async |method, [argument]| {
		let params = Array::of1(&JsValue::from_str(&argument));
		let returned = request
			.call2(&JsValue::UNDEFINED, &JsValue::from_str(method), &params)
			.map_err(js_to_string)?;
		let result = await_optional_promise(returned).await?;
		let json = JSON::stringify(&result).map_err(js_to_string)?;
		// Undefined or malformed callback output is a missing verdict, not a network failure.
		Ok(json
			.as_string()
			.and_then(|text| serde_json::from_str::<Value>(&text).ok())
			.unwrap_or(Value::Null))
	})
	.await;
	let json = match result {
		Ok(outcome) => serde_json::to_string(&outcome).map_err(js_error)?,
		Err(error) => {
			let code = match error {
				HostStatementError::MalformedResult => "malformedResult",
				HostStatementError::Transport(_) => "transport",
				_ => "statement",
			};
			json!({ "status": "failed", "code": code, "reason": error.to_string() }).to_string()
		},
	};
	JSON::parse(&json).map(JsCast::unchecked_into)
}

/// Make the parameters for `statement_subscribeStatement` using a supported filter.
#[wasm_bindgen(js_name = hostStatementSubscriptionParams)]
pub fn host_statement_subscription_params(
	mode: &str,
	topics_flat: &[u8],
) -> Result<JsValue, JsValue> {
	let topics = topics(topics_flat)?;
	if mode == "any" && topics.is_empty() {
		return Ok(Array::of1(&JsValue::from_str("any")).into());
	}
	let filter = match mode {
		"matchAll" => TopicFilter::MatchAll(topics.to_vec()),
		"matchAny" => TopicFilter::MatchAny(topics.to_vec()),
		_ => return Err(JsValue::from_str("invalid statement subscription filter")),
	};
	let (kind, topics) = validated_topic_filter(filter).map_err(js_error)?;
	JSON::parse(&json!([statement_topic_filter(kind, &topics)]).to_string())
}

/// Parse a `newStatements` result from the subscription selected by the host.
#[wasm_bindgen(js_name = parseHostStatementBatch)]
pub fn parse_host_statement_batch(
	subscription_id: String,
	result: &str,
) -> Result<HostStatementBatch, JsValue> {
	let result = serde_json::from_str(result).map_err(js_error)?;
	let page = parse_new_statements_result(subscription_id, &result).map_err(js_error)?;
	let statements = Array::new();
	for statement in page.statements {
		statements.push(&Uint8Array::from(statement.as_slice()));
	}
	let batch = Object::new();
	put(&batch, "statements", &statements)?;
	put(&batch, "remaining", &page.remaining.map_or(JsValue::UNDEFINED, JsValue::from))?;
	Ok(batch.unchecked_into())
}

fn topics(bytes: &[u8]) -> Result<&[[u8; 32]], JsValue> {
	let (topics, rest) = bytes.as_chunks::<32>();
	if !rest.is_empty() {
		return Err(JsValue::from_str("each topic must be 32 bytes"));
	}
	Ok(topics)
}

fn fixed<const N: usize>(bytes: &[u8], field: &str) -> Result<[u8; N], JsValue> {
	bytes
		.try_into()
		.map_err(|_| JsValue::from_str(&format!("{field} must be {N} bytes")))
}

fn checked_u32(value: f64, field: &str) -> Result<u32, JsValue> {
	if !(0.0..=f64::from(u32::MAX)).contains(&value) || value.fract() != 0.0 {
		return Err(JsValue::from_str(&format!("{field} must be an unsigned 32-bit integer")));
	}
	Ok(value as u32)
}

fn put(object: &Object, key: &str, value: &JsValue) -> Result<(), JsValue> {
	Reflect::set(object, &JsValue::from_str(key), value).map(drop)
}

fn js_error(error: impl core::fmt::Display) -> JsValue {
	JsValue::from_str(&error.to_string())
}
