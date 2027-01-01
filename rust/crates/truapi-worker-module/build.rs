//! Builds the module for WASI with the WASI SDK `make worker-module` passes, and with the
//! C library functions the crate replaces.

const SDK: &str = "WASI_SDK";

/// C library functions the crate defines its own version of, as `__wrap_<name>`.
const OVERRIDDEN_LIB_FUNCTIONS: &[&str] = &["localtime_r"];

fn main() {
	println!("cargo::rerun-if-env-changed={SDK}");
	if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("wasi") {
		return;
	}
	require_wasi_sdk();
	override_lib_functions();
}

fn require_wasi_sdk() {
	assert!(
		std::env::var_os(SDK).is_some(),
		"build the worker module with `make worker-module` at the repository root, which compiles \
		 QuickJS with the WASI SDK it pins"
	);
}

/// Have the linker send every call of an overridden function to the crate's version.
fn override_lib_functions() {
	for name in OVERRIDDEN_LIB_FUNCTIONS {
		println!("cargo::rustc-link-arg-cdylib=--wrap={name}");
	}
}
