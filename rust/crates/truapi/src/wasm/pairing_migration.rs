use js_sys::{Array, Uint8Array};
use parity_scale_codec::{DecodeAll, Encode};
use wasm_bindgen::prelude::*;
use zeroize::Zeroizing;

use super::{WasmPairingHostRuntime, product_id_from_js};
use crate::pairing_migration::{
	LegacyBulletinSlots, LegacyPairedSession, LegacyPairing, stage_legacy_pairing,
};

#[wasm_bindgen]
impl WasmPairingHostRuntime {
	/// Stage old pairing records for a trusted host to persist atomically before activation.
	/// Each returned entry is `[encodedCoreStorageKey, opaqueValue]`, both `Uint8Array`.
	/// No storage writes or network operations are performed here.
	#[wasm_bindgen(js_name = stageLegacyPairing)]
	pub fn stage_legacy_pairing(
		&self,
		mut source_chains: &[u8],
		device: Vec<u8>,
		session: Option<Vec<u8>>,
		expected_identity: Option<Vec<u8>>,
		bulletin_slots: Option<Vec<u8>>,
		source_session_digest: Option<Vec<u8>>,
	) -> Result<Array, JsValue> {
		let device = Zeroizing::new(device);
		let session = session.map(Zeroizing::new);
		let bulletin_slots = bulletin_slots.map(Zeroizing::new);
		let slots = match (&bulletin_slots, source_session_digest) {
			(None, None) => None,
			(Some(bytes), Some(digest)) => Some(LegacyBulletinSlots {
				bytes,
				source_session_digest: digest
					.try_into()
					.map_err(|_| rejected("expected a 32-byte source session digest"))?,
			}),
			_ => {
				return Err(rejected(
					"Bulletin slots and source session digest must be provided together",
				));
			},
		};
		let session = match (&session, expected_identity, slots) {
			(None, None, None) => None,
			(Some(bytes), Some(identity), bulletin_slots) => Some(LegacyPairedSession {
				bytes,
				expected_peer_identity: identity
					.try_into()
					.map_err(|_| rejected("expected a 32-byte paired identity"))?,
				bulletin_slots,
			}),
			_ => {
				return Err(rejected(
					"paired metadata or slots are missing the session they belong to",
				));
			},
		};
		let source_chains = <[[u8; 32]; 3]>::decode_all(&mut source_chains).map_err(|_| {
			rejected("expected legacy Asset Hub, People and Bulletin genesis hashes")
		})?;
		let records = stage_legacy_pairing(
			self.runtime.stack(),
			LegacyPairing { source_chains, device: &device, session },
		)
		.map_err(rejected)?;
		let result = Array::new();
		for record in records {
			let entry = Array::new();
			entry.push(&Uint8Array::from(record.key.encode().as_slice()));
			entry.push(&Uint8Array::from(record.value.as_slice()));
			result.push(&entry);
		}
		Ok(result)
	}

	/// Export the active pairing in the canonical opaque session format.
	/// The trusted host must handle the returned bytes as credentials.
	#[wasm_bindgen(js_name = exportActivePairing)]
	pub fn export_active_pairing(&self) -> Option<Vec<u8>> {
		self.runtime.export_active_pairing()
	}

	/// Start the shared pairing flow on behalf of a served product.
	/// The typed `authStateChanged` host callback carries progress and terminal status.
	#[wasm_bindgen(js_name = startPairing)]
	pub async fn start_pairing(&self, product_id: String) -> Result<(), JsValue> {
		let product = product_id_from_js(&product_id)?;
		self.runtime.stack().require_served(&product).map_err(rejected)?;
		self.runtime.login(&product).await?;
		Ok(())
	}
}

fn rejected(reason: impl core::fmt::Display) -> JsValue {
	JsValue::from_str(&reason.to_string())
}
