//! Sends the module's `localtime_r` calls to the crate's own, which asks the host.

fn main() {
	if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
		println!("cargo::rustc-link-arg-cdylib=--wrap=localtime_r");
		println!("cargo::rustc-link-arg-cdylib=-zstack-size=4194304");
	}
}
