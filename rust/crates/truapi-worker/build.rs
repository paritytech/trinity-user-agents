//! Chooses the engines this build has, and compiles the sandboxed guest when it is one.

use std::{env, path::Path};

fn main() {
	println!("cargo::rustc-check-cfg=cfg(linked_engine)");
	println!("cargo::rustc-check-cfg=cfg(sandbox_engine)");
	let target_os =
		env::var("CARGO_CFG_TARGET_OS").expect("cargo sets CARGO_CFG_TARGET_OS for build scripts");
	// A phone runs products the user did not choose to trust, so its build has no engine
	// outside the sandbox.
	let phone = matches!(target_os.as_str(), "ios" | "android");
	if !phone {
		println!("cargo::rustc-cfg=linked_engine");
	}
	if phone || env::var_os("CARGO_FEATURE_SANDBOX").is_some() {
		println!("cargo::rustc-cfg=sandbox_engine");
		sandbox::compile();
	}
}

mod sandbox {
	use super::Path;

	/// Most nested wasm calls before the guest traps. A script's call takes one to five of
	/// them. Each is a native stack frame of at most 1.5 KiB at this optimisation level,
	/// so the worker thread's stack in `sandbox.rs` holds them all, and the guest's own
	/// stack inside its memory, sized in `truapi-worker-module`'s `build.rs`, holds a
	/// script that nests this deep.
	const MAX_CALL_DEPTH: &str = "8000";

	pub fn compile() {
		let generated = Path::new("generated");
		let guest = generated.join("guest.c");
		println!("cargo::rerun-if-changed=generated");
		println!("cargo::rerun-if-changed=sandbox/shim.c");
		println!("cargo::rerun-if-changed=sandbox/call_depth.h");
		assert!(
			guest.is_file(),
			"the translated worker guest is missing: run `make worker-module` at the repository root"
		);
		cc::Build::new()
			.file(guest)
			.file(generated.join("wasm-rt-impl.c"))
			.file(generated.join("wasm-rt-mem-impl.c"))
			.file(generated.join("wasm-rt-exceptions-impl.c"))
			.file("sandbox/shim.c")
			.include(generated)
			// A bounds check on every access, with no guard pages and no signal handler.
			.define("WASM_RT_USE_MMAP", "0")
			.define("WASM_RT_MEMCHECK_BOUNDS_CHECK", "1")
			.define("WASM_RT_MEMCHECK_GUARD_PAGES", "0")
			.define("WASM_RT_SKIP_SIGNAL_RECOVERY", "1")
			.define("WASM_RT_STACK_DEPTH_COUNT", "1")
			.define("TRUAPI_WORKER_SANDBOX_MAX_CALL_DEPTH", MAX_CALL_DEPTH)
			.flag("-include")
			.flag("sandbox/call_depth.h")
			// The guest is an interpreter, and unoptimised it is several times slower.
			.opt_level(2)
			.debug(false)
			.warnings(false)
			.compile("truapi_worker_guest_sandbox");
	}
}
