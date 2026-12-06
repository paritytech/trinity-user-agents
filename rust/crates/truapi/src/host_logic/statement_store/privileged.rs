use parity_scale_codec::{Compact, Encode};
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use super::{
	SUBMIT_STATEMENT_METHOD, StatementField, StatementProof, StatementStoreParseError,
	statement::verify_sr25519_signature, statement_fields_from_v01, statement_signing_payload,
	statement_submit_argument, verify_statement_signer,
};
use crate::latest;

const V2_PRIORITY_EPOCH: u32 = 1_763_164_800;
const V2_LIFETIME_SECS: u32 = 3600;

/// One-hour v2 expiry and its priority. With no override, priority is seconds
/// since 2025-11-15 UTC, floored at zero.
pub fn statement_v2_expiry(now_secs: u32, priority: Option<u32>) -> Option<u64> {
	let until = now_secs.checked_add(V2_LIFETIME_SECS)?;
	let priority = priority.unwrap_or_else(|| now_secs.saturating_sub(V2_PRIORITY_EPOCH));
	Some((u64::from(until) << 32) | u64::from(priority))
}

/// An unsigned statement prepared for a trusted host signer. The payload
/// excludes the SCALE vector prefix and the proof field.
pub struct HostStatement {
	payload: Vec<u8>,
	signed_field_count: Compact<u32>,
}

impl HostStatement {
	/// Prepare the existing statement fields without requiring a product or namespace.
	pub fn prepare(statement: latest::Statement) -> Result<Self, HostStatementError> {
		if statement.proof.is_some() {
			return Err(HostStatementError::Fields("statement already has a proof".into()));
		}
		let fields = statement_fields_from_v01(statement).map_err(HostStatementError::Fields)?;
		if fields.is_empty() {
			return Err(HostStatementError::Fields("statement has no fields".into()));
		}
		let signed_field_count = Compact(fields.len() as u32 + 1);
		let payload = statement_signing_payload(&fields).map_err(HostStatementError::Fields)?;
		Ok(Self { payload, signed_field_count })
	}

	/// Sign with the host-selected sr25519 signer. Reject a callback signature
	/// that does not verify for the exact payload and expected public key.
	pub async fn sign(
		&self,
		signer: [u8; 32],
		sign: impl AsyncFnOnce(&[u8]) -> Result<[u8; 64], String>,
	) -> Result<Vec<u8>, HostStatementError> {
		let signature = sign(&self.payload).await.map_err(HostStatementError::Signer)?;
		verify_sr25519_signature(&signer, &signature, &self.payload)?;
		let proof = StatementField::Proof(StatementProof::Sr25519 { signature, signer });
		let mut bytes = Vec::with_capacity(
			self.signed_field_count.encoded_size() + proof.encoded_size() + self.payload.len(),
		);
		self.signed_field_count.encode_to(&mut bytes);
		proof.encode_to(&mut bytes);
		bytes.extend_from_slice(&self.payload);
		Ok(bytes)
	}
}

/// An error outside the remote statement store's verdict.
#[derive(Debug, Error)]
pub enum HostStatementError {
	/// The requested signed fields cannot form a statement.
	#[error("invalid statement fields: {0}")]
	Fields(String),
	/// The trusted key service did not produce a signature.
	#[error("statement signer failed: {0}")]
	Signer(String),
	/// The bytes or proof failed validation.
	#[error(transparent)]
	Invalid(#[from] StatementStoreParseError),
	/// The trusted transport did not return an RPC result.
	#[error("statement transport failed: {0}")]
	Transport(String),
	/// The RPC result is not a recognized statement submission verdict.
	#[error("malformed statement_submit result")]
	MalformedResult,
}

/// A decoded store verdict, separate from transport or codec failure.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum HostStatementSubmitOutcome {
	/// The statement was accepted as new.
	New,
	/// The statement was already present.
	Known,
	/// The statement is known but has expired.
	KnownExpired,
	/// The store refused valid data, for example because allowance is missing.
	Rejected {
		/// Exact remote verdict, including the reason and any details.
		response: Value,
	},
	/// The store considered the statement invalid.
	Invalid {
		/// Exact remote verdict, including the reason and any details.
		response: Value,
	},
	/// The store reported an internal failure as a verdict.
	InternalError {
		/// Exact remote verdict.
		response: Value,
	},
}

/// Submit a signed statement through the transport the trusted host chose.
/// The callback returns the RPC result, not a full JSON-RPC frame.
pub async fn submit_host_statement(
	statement: &[u8],
	request: impl AsyncFnOnce(&'static str, [String; 1]) -> Result<Value, String>,
) -> Result<HostStatementSubmitOutcome, HostStatementError> {
	verify_statement_signer(statement, None)?;
	let response = request(SUBMIT_STATEMENT_METHOD, [statement_submit_argument(statement)])
		.await
		.map_err(HostStatementError::Transport)?;
	match response.get("status").and_then(Value::as_str) {
		Some("new") => Ok(HostStatementSubmitOutcome::New),
		Some("known") => Ok(HostStatementSubmitOutcome::Known),
		Some("knownExpired") => Ok(HostStatementSubmitOutcome::KnownExpired),
		Some("rejected") => Ok(HostStatementSubmitOutcome::Rejected { response }),
		Some("invalid") => Ok(HostStatementSubmitOutcome::Invalid { response }),
		Some("internalError") => Ok(HostStatementSubmitOutcome::InternalError { response }),
		_ => Err(HostStatementError::MalformedResult),
	}
}

#[cfg(test)]
mod tests;
