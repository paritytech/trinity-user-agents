import { initializeCore } from "../core-loader.js";

type TestingBindings = typeof import("../wasm/testing/index.js");

let core: Promise<TestingBindings> | undefined;

/** Load the test host core and its module-wide background executor once. */
export function loadTestingCore(wasmUrl?: string): Promise<TestingBindings> {
  if (wasmUrl) {
    return import(/* @vite-ignore */ wasmUrl).then(
      (bindings: TestingBindings) =>
        initializeCore(bindings, new URL("./truapi.wasm", wasmUrl), {
          wasm: new URL("./truapi_verifiable_bg.wasm", wasmUrl),
          glue: new URL("./truapi_verifiable.js", wasmUrl),
        }),
    );
  }
  return (core ??= import("../wasm/testing/index.js").then((bindings) =>
    initializeCore(
      bindings,
      new URL("../wasm/testing/truapi.wasm", import.meta.url),
      {
        wasm: new URL(
          "../wasm/testing/truapi_verifiable_bg.wasm",
          import.meta.url,
        ),
        glue: new URL("../wasm/testing/truapi_verifiable.js", import.meta.url),
      },
    ),
  ));
}
