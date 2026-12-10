import { uniffiInitAsync } from "./wasm/bindings/index.js";

await uniffiInitAsync(new URL("./wasm/bindings/truapi.wasm", import.meta.url));

export { parseProductId, ProductIdError } from "./wasm/bindings/truapi.js";
