import { loadCore } from "./core-loader.js";

const core = await loadCore();

export const parseProductId = core.parseProductId;
export const ProductIdError: typeof import("./wasm/web/truapi.js").ProductIdError =
  core.ProductIdError;
