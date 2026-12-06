use wasm_bindgen::prelude::*;

use super::WasmSigningHostRuntime;
use crate::WalletPersonhood;

#[wasm_bindgen]
impl WasmSigningHostRuntime {
	/// Capture host-only personhood operations for the current activation.
	#[wasm_bindgen(js_name = walletPersonhood)]
	pub fn wallet_personhood(&self) -> Option<WasmWalletPersonhood> {
		self.runtime.wallet_personhood().map(WasmWalletPersonhood)
	}
}

/// A host-only capability for one local activation, carrying no key material.
#[wasm_bindgen(js_name = WalletPersonhood)]
pub struct WasmWalletPersonhood(WalletPersonhood);

#[wasm_bindgen(js_class = WalletPersonhood)]
impl WasmWalletPersonhood {
	/// Build the attester's authentication proof bound to the expected signer and exact body hash.
	#[wasm_bindgen(js_name = attesterProof)]
	pub fn attester_proof(
		&self,
		client_id: &[u8],
		challenge: &[u8],
		body_digest: &[u8],
	) -> Result<Vec<u8>, JsValue> {
		self.0
			.attester_proof(bytes32(client_id)?, challenge, bytes32(body_digest)?)
			.map(|proof| proof.to_vec())
			.map_err(failed)
	}

	/// Build the attester registration JSON without submitting the request.
	#[wasm_bindgen(js_name = registrationBody)]
	pub async fn registration_body(
		&self,
		candidate: Vec<u8>,
		verifier: Vec<u8>,
		username: String,
		reserved: Option<String>,
	) -> Result<String, JsValue> {
		self.0
			.registration_body(
				bytes32(&candidate)?,
				bytes32(&verifier)?,
				&username,
				reserved.as_deref(),
			)
			.await
			.map_err(failed)
	}

	/// Return the JSON allowance observation, with a separate status and block per chain.
	#[wasm_bindgen(js_name = allowanceView)]
	pub async fn allowance_view(
		&self,
		statement_account: Vec<u8>,
		pgas_account: Vec<u8>,
	) -> Result<String, JsValue> {
		let view = self
			.0
			.allowances(bytes32(&statement_account)?, bytes32(&pgas_account)?)
			.await
			.map_err(failed)?;
		serde_json::to_string(&view).map_err(failed)
	}
	/// Observe imported, pruned, or pending status of a lite ring revision without submitting.
	#[wasm_bindgen(js_name = liteRingRevision)]
	pub async fn lite_ring_revision(&self, index: u32, revision: u32) -> Result<String, JsValue> {
		let view = self.0.lite_ring_revision(index, revision).await.map_err(failed)?;
		serde_json::to_string(&view).map_err(failed)
	}
}

fn bytes32(bytes: &[u8]) -> Result<[u8; 32], JsValue> {
	bytes.try_into().map_err(|_| failed("expected 32 bytes"))
}

fn failed(reason: impl core::fmt::Display) -> JsValue {
	JsValue::from_str(&reason.to_string())
}
