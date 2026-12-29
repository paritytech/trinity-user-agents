//! Fails a build of the module for WASI that was not given a WASI SDK through `WASI_SDK`,
//! which `make worker-module` sets.

const SDK: &str = "WASI_SDK";

fn main() {
	println!("cargo::rerun-if-env-changed={SDK}");
	let builds_module = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("wasi");
	assert!(
		!builds_module || std::env::var_os(SDK).is_some(),
		"build the worker module with `make worker-module` at the repository root, which compiles \
		 QuickJS with the WASI SDK it pins"
	);
}
