//! Builds the module for WASI with the WASI SDK `make worker-module` passes, with the C
//! library functions the crate replaces, and with a stack sized for the calls the sandbox
//! lets it nest.

const SDK: &str = "WASI_SDK";

/// C library functions the crate defines its own version of, as `__wrap_<name>`.
const OVERRIDDEN_LIB_FUNCTIONS: &[&str] = &["localtime_r"];

/// Bytes of stack inside the module's memory. A script's call takes up to 500 of them,
/// and `truapi-worker`'s `build.rs` ends the guest at `MAX_CALL_DEPTH` nested calls,
/// before a script that nests that deep runs out of this.
const STACK_BYTES: u32 = 4 << 20;

fn main() {
	println!("cargo::rerun-if-env-changed={SDK}");
	if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("wasi") {
		return;
	}
	require_wasi_sdk();
	override_lib_functions();
	println!("cargo::rustc-link-arg-cdylib=-zstack-size={STACK_BYTES}");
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
