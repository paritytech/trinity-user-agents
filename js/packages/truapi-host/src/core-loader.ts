import { initializeRuntimeEnvironment } from "./runtime-environment.js";
import type { VrfAssets } from "./runtime-environment.js";

type WebBindings = typeof import("./wasm/web/index.js");
type TestingBindings = typeof import("./wasm/testing/index.js");

export type CoreBindings = WebBindings | TestingBindings;

/** Initialize a generated core module and its module-wide background executor. */
export async function initializeCore<Bindings extends CoreBindings>(
  bindings: Bindings,
  wasm: URL,
  vrf: VrfAssets,
): Promise<Bindings> {
  if (wasm.protocol === "file:") {
    const fsModule = "node:fs/promises";
    const { readFile } = (await import(
      /* @vite-ignore */ /* webpackIgnore: true */ fsModule
    )) as typeof import("node:fs/promises");
    await bindings.uniffiInitAsync(new Uint8Array(await readFile(wasm)));
  } else {
    await bindings.uniffiInitAsync(wasm);
  }
  initializeRuntimeEnvironment(bindings, vrf);
  return bindings;
}

let core: Promise<WebBindings> | undefined;

/** Load the production core shared by the host and its pure helper entry points. */
export function loadCore(): Promise<WebBindings> {
  return (core ??= import("./wasm/web/index.js").then((bindings) =>
    initializeCore(
      bindings,
      new URL("./wasm/web/truapi.wasm", import.meta.url),
      {
        wasm: new URL("./wasm/web/truapi_verifiable_bg.wasm", import.meta.url),
        glue: new URL("./wasm/web/truapi_verifiable.js", import.meta.url),
      },
    ),
  ));
}
