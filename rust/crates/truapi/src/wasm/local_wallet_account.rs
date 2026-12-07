use parity_scale_codec::DecodeAll;
use wasm_bindgen::prelude::*;
use zeroize::Zeroizing;

use super::{WasmSigningHostRuntime, product_id_from_js};
use crate::{LocalWalletAccount, host_logic::root_entropy::RootEntropy, latest};

/// Validate an English recovery phrase without changing the active account.
#[wasm_bindgen(js_name = validateLocalMnemonic)]
pub fn validate_local_mnemonic(phrase: String) -> Result<(), JsValue> {
	let phrase = Zeroizing::new(phrase);
	bip39::Mnemonic::parse_in(bip39::Language::English, phrase.as_str())
		.map(drop)
		.map_err(js_error)
}

/// Generate a 24-word recovery phrase for the trusted host to protect.
#[wasm_bindgen(js_name = generateLocalMnemonic)]
pub fn generate_local_mnemonic() -> Result<String, JsValue> {
	let mut entropy = Zeroizing::new([0; 32]);
	getrandom::getrandom(&mut *entropy).map_err(js_error)?;
	Ok(bip39::Mnemonic::from_entropy(&*entropy).map_err(js_error)?.to_string())
}

#[wasm_bindgen]
impl WasmSigningHostRuntime {
	/// Activate through the same wallet authority as `activateLocalSession`.
	#[wasm_bindgen(js_name = activateLocalMnemonic)]
	pub async fn activate_local_mnemonic(
		&self,
		phrase: String,
		lite_username: Option<String>,
	) -> Result<(), JsValue> {
		let entropy = RootEntropy::from_mnemonic(&Zeroizing::new(phrase)).map_err(js_error)?;
		self.runtime
			.activate_local_session_with_identity(entropy, lite_username)
			.await?;
		Ok(())
	}

	/// Capture the current local activation for host service operations.
	#[wasm_bindgen(js_name = localWalletAccount)]
	pub fn local_wallet_account(&self) -> Option<WasmLocalWalletAccount> {
		self.runtime.local_wallet_account().map(WasmLocalWalletAccount)
	}
}

/// Access only to the activation that created this handle, with no key bytes.
#[wasm_bindgen(js_name = LocalWalletAccount)]
pub struct WasmLocalWalletAccount(pub(super) LocalWalletAccount);

#[wasm_bindgen(js_class = LocalWalletAccount)]
impl WasmLocalWalletAccount {
	/// The active root public key.
	#[wasm_bindgen(js_name = rootPublicKey)]
	pub fn root_public_key(&self) -> Result<Vec<u8>, JsValue> {
		self.0.root_public_key().map(|key| key.to_vec()).map_err(js_error)
	}

	/// The active identity key on the selected stack.
	#[wasm_bindgen(js_name = identityPublicKey)]
	pub fn identity_public_key(&self) -> Result<Vec<u8>, JsValue> {
		self.0.identity_public_key().map(|key| key.to_vec()).map_err(js_error)
	}

	/// The same-stack legacy identity key, without changing the runtime identity.
	#[wasm_bindgen(js_name = legacyIdentityPublicKey)]
	pub fn legacy_identity_public_key(&self) -> Result<Vec<u8>, JsValue> {
		self.0.legacy_identity_public_key().map(|key| key.to_vec()).map_err(js_error)
	}

	/// Use the canonical SCALE derivation index underneath a served product.
	#[wasm_bindgen(js_name = productPublicKey)]
	pub fn product_public_key(&self, product_id: &str, index: &[u8]) -> Result<Vec<u8>, JsValue> {
		let dot_ns_identifier = product_id_from_js(product_id)?;
		let mut index = index;
		let derivation_index = latest::DerivationIndex::decode_all(&mut index).map_err(js_error)?;
		self.0
			.product_public_key(latest::ProductAccountId { dot_ns_identifier, derivation_index })
			.map(|key| key.to_vec())
			.map_err(js_error)
	}

	/// Sign only canonical Statement Store fields, never arbitrary bytes.
	#[wasm_bindgen(js_name = signStatementPayload)]
	pub fn sign_statement_payload(
		&self,
		expected_signer: &[u8],
		fields: &[u8],
	) -> Result<Vec<u8>, JsValue> {
		let expected_signer = expected_signer
			.try_into()
			.map_err(|_| js_error("expected a 32-byte statement signer"))?;
		self.0
			.sign_statement(expected_signer, fields)
			.map(|signature| signature.to_vec())
			.map_err(js_error)
	}
}

fn js_error(error: impl core::fmt::Display) -> JsValue {
	JsValue::from_str(&error.to_string())
}
