The build pins [uniffi-bindgen-react-native at 2c2a724](https://github.com/VIDLG/uniffi-bindgen-react-native/tree/2c2a72425a483abea187453542afd2b27e8bf2ca) for UniFFI 0.32 metadata and applies `ubrn.patch` to its sources.

The generator uses the same TypeScript name for custom type declarations and references, including Rust's `u128`. The runtime uses `lowerHandle` for foreign objects both as direct arguments and inside records, options and sequences. That runtime fix follows [upstream PR 537](https://github.com/jhugman/uniffi-bindgen-react-native/pull/537).

The WASM runtime keeps lowered arguments in JavaScript-owned buffers until the call marshals them into Rust memory. Allocating a later argument therefore cannot detach an earlier argument when WASM memory grows.

Each generated bundle includes the corrected runtime, its MPL-2.0 license and the modified runtime source. `@ubjs/core` and `@ubjs/wasm` imports resolve to that same runtime during bundling. Generated TypeScript is checked without changes.
