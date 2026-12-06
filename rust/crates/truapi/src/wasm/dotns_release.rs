use js_sys::{Function, JSON, Uint8Array};
use serde_json::{Value, json};
use wasm_bindgen::{JsCast, prelude::*};

use super::await_optional_promise;
use crate::{DotnsAppRelease, DotnsReleaseContext, DotnsReleaseDeployment};

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = r#"
/** Run a view on the selected verified chain at one pinned block. Null means the method is unsupported. */
export type DotnsReleaseView = (contract: Uint8Array, call: Uint8Array) => Uint8Array | null | Promise<Uint8Array | null>;
export type DotnsReleaseLookup =
  | { status: "found"; layout: "legacy"; cid: string; owner: string | null }
  | { status: "found"; layout: "manifest"; cid: string; owner: string; appVersion: string; executableManifest: string }
  | { status: "missing" }
  | { status: "failed"; reason: string };
"#;

#[wasm_bindgen]
extern "C" {
	#[wasm_bindgen(typescript_type = "DotnsReleaseView")]
	pub type DotnsReleaseView;

	#[wasm_bindgen(typescript_type = "DotnsReleaseLookup")]
	pub type DotnsReleaseLookup;
}

/// Resolve one App release without opening a runtime or a network connection.
/// The host scopes the callback and contracts to the same verified chain and block.
#[wasm_bindgen(js_name = lookupDotnsAppRelease)]
pub async fn lookup_dotns_app_release(
	name: String,
	tld: String,
	registry: Option<Vec<u8>>,
	fixed_legacy_resolver: Option<Vec<u8>>,
	view: DotnsReleaseView,
) -> Result<DotnsReleaseLookup, JsValue> {
	let response = match deployment(registry, fixed_legacy_resolver) {
		Ok(deployment) => {
			let view = view
				.dyn_ref::<Function>()
				.ok_or_else(|| JsValue::from_str("expected a view callback"))?;
			let release = DotnsReleaseContext { tld: &tld, deployment }
				.resolve(&name, async |dest, input| {
					let output = view
						.call2(
							&JsValue::UNDEFINED,
							&Uint8Array::from(dest.as_slice()),
							&Uint8Array::from(input.as_slice()),
						)
						.map_err(super::js_to_string)?;
					let output = await_optional_promise(output).await?;
					if output.is_null() {
						return Ok(None);
					}
					output
						.dyn_into::<Uint8Array>()
						.map(|bytes| Some(bytes.to_vec()))
						.map_err(|_| "view callback must return bytes or null".to_string())
				})
				.await;
			match release {
				Ok(Some(release)) => release_json(release),
				Ok(None) => json!({ "status": "missing" }),
				Err(error) => json!({ "status": "failed", "reason": error.to_string() }),
			}
		},
		Err(reason) => json!({ "status": "failed", "reason": reason }),
	};
	JSON::parse(&response.to_string()).map(JsCast::unchecked_into)
}

fn deployment(
	registry: Option<Vec<u8>>,
	fixed: Option<Vec<u8>>,
) -> Result<DotnsReleaseDeployment, &'static str> {
	let parse = |bytes: Vec<u8>| {
		let address =
			<[u8; 20]>::try_from(bytes).map_err(|_| "contract address must be 20 bytes")?;
		if address == [0; 20] {
			return Err("contract address must be nonzero");
		}
		Ok(address)
	};
	match (registry.map(parse).transpose()?, fixed.map(parse).transpose()?) {
		(Some(registry), fixed_legacy_resolver) => {
			Ok(DotnsReleaseDeployment::Registry { registry, fixed_legacy_resolver })
		},
		(None, Some(resolver)) => Ok(DotnsReleaseDeployment::FixedLegacy { resolver }),
		(None, None) => Err("a DotNS registry or fixed resolver is required"),
	}
}

fn release_json(release: DotnsAppRelease) -> Value {
	let owner_hex = |owner| format!("0x{}", hex::encode(owner));
	match release {
		DotnsAppRelease::Legacy { cid, owner } => json!({
			"status": "found", "layout": "legacy", "cid": cid, "owner": owner.map(owner_hex),
		}),
		DotnsAppRelease::Versioned { cid, owner, app_version, executable_manifest } => json!({
			"status": "found", "layout": "manifest", "cid": cid, "owner": owner_hex(owner),
			"appVersion": app_version, "executableManifest": executable_manifest,
		}),
	}
}
