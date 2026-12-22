//! Links the module: its `localtime_r` calls go to the crate's own, which asks the host,
//! and its stack is sized for the calls the sandbox lets it nest.

/// Bytes of stack inside the module's memory. A script's call takes up to 500 of them,
/// and `truapi-worker`'s `build.rs` ends the guest at `MAX_CALL_DEPTH` nested calls,
/// before a script that nests that deep runs out of this.
const STACK_BYTES: u32 = 4 << 20;

fn main() {
	if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
		println!("cargo::rustc-link-arg-cdylib=--wrap=localtime_r");
		println!("cargo::rustc-link-arg-cdylib=-zstack-size={STACK_BYTES}");
	}
}
