//! Compiles the sandboxed guest when the `sandbox` feature is on.

fn main() {
	#[cfg(feature = "sandbox")]
	sandbox::compile();
}

#[cfg(feature = "sandbox")]
mod sandbox {
	use std::path::Path;

	/// Most nested wasm calls before the guest traps, which is about how deep a script may
	/// recurse. Each is a native stack frame of at most 1.5 KiB at this optimisation
	/// level, so the worker thread's stack in `script_worker.rs` holds them all. Much
	/// deeper, the guest's own 1 MiB stack inside its memory runs out first, which traps
	/// as an access outside it.
	const MAX_CALL_DEPTH: &str = "2000";

	pub fn compile() {
		let generated = Path::new("generated");
		let guest = generated.join("guest.c");
		println!("cargo:rerun-if-changed=generated");
		println!("cargo:rerun-if-changed=sandbox/shim.c");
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
			.define("WASM_RT_MAX_CALL_STACK_DEPTH", MAX_CALL_DEPTH)
			// The guest is an interpreter, and unoptimised it is several times slower.
			.opt_level(2)
			.debug(false)
			.warnings(false)
			.compile("truapi_worker_guest_sandbox");
	}
}
