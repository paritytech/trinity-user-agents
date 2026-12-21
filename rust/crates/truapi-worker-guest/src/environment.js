// What a product worker's code finds on the global object. A script that needs the
// raw host bindings captures them in its closure, and the guest removes them from the
// global object before any worker code runs.
(() => {
  const host = globalThis.__host;

  const asBytes = (input) =>
    input instanceof Uint8Array
      ? input
      : ArrayBuffer.isView(input)
        ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength)
        : new Uint8Array(input);

  const describe = (value) => {
    if (typeof value === "string") return value;
    if (value instanceof Error) return `${value.name}: ${value.message}${value.stack ? `\n${value.stack}` : ""}`;
    try {
      return JSON.stringify(value);
    } catch {
      return String(value);
    }
  };
  const line = (log) => (...values) => log(values.map(describe).join(" "));
  globalThis.console = Object.freeze({
    debug: line(host.logDebug),
    log: line(host.logInfo),
    info: line(host.logInfo),
    warn: line(host.logWarn),
    error: line(host.logError),
  });

  const timers = new Map();
  let nextTimerId = 1;
  const schedule = (callback, delay, args, repeat) => {
    const id = nextTimerId++;
    const ms = Math.max(0, Number(delay) || 0);
    timers.set(id, { callback, args, repeat: repeat ? ms : null });
    host.timerSet(id, ms);
    return id;
  };
  const cancel = (id) => {
    if (timers.delete(id)) host.timerClear(id);
  };
  globalThis.setTimeout = (callback, delay, ...args) => schedule(callback, delay, args, false);
  globalThis.setInterval = (callback, delay, ...args) => schedule(callback, delay, args, true);
  globalThis.clearTimeout = cancel;
  globalThis.clearInterval = cancel;
  globalThis.queueMicrotask = (callback) => {
    if (typeof callback !== "function") throw new TypeError("queueMicrotask needs a function");
    Promise.resolve().then(callback);
  };
  globalThis.__truapi_fire_timer = (id) => {
    const timer = timers.get(id);
    if (!timer) return;
    if (timer.repeat === null) timers.delete(id);
    else host.timerSet(id, timer.repeat);
    timer.callback(...timer.args);
  };

  globalThis.performance = Object.freeze({ now: () => host.now() });

  globalThis.crypto = Object.freeze({
    getRandomValues(array) {
      new Uint8Array(array.buffer, array.byteOffset, array.byteLength).set(host.randomBytes(array.byteLength));
      return array;
    },
  });

  globalThis.TextEncoder = class TextEncoder {
    get encoding() {
      return "utf-8";
    }
    encode(text = "") {
      return host.utf8Encode(String(text));
    }
  };
  const UTF8_LABELS = ["utf-8", "utf8", "unicode-1-1-utf-8", "unicode11utf8", "unicode20utf8", "x-unicode20utf8"];
  globalThis.TextDecoder = class TextDecoder {
    #fatal;
    #ignoreBOM;
    constructor(label = "utf-8", options = {}) {
      if (!UTF8_LABELS.includes(String(label).trim().toLowerCase())) {
        throw new RangeError(`TextDecoder decodes UTF-8, not ${label}`);
      }
      this.#fatal = Boolean(options?.fatal);
      this.#ignoreBOM = Boolean(options?.ignoreBOM);
    }
    get encoding() {
      return "utf-8";
    }
    get fatal() {
      return this.#fatal;
    }
    get ignoreBOM() {
      return this.#ignoreBOM;
    }
    decode(input) {
      if (input === undefined) return "";
      const text = host.utf8Decode(asBytes(input), this.#fatal);
      return !this.#ignoreBOM && text.startsWith("\uFEFF") ? text.slice(1) : text;
    }
  };

  // The frame channel, in the shape `@parity/truapi`'s getClientSync() looks
  // for. It serves one client, so a later subscriber replaces the earlier one.
  let frameListener = null;
  globalThis.__truapi_deliver = (frame) => {
    if (frameListener) frameListener(frame);
  };
  Object.defineProperty(globalThis, "__HOST_API_TRANSPORT__", {
    value: Object.freeze({
      postMessage: (frame) => host.frameOut(asBytes(frame)),
      subscribe(callback) {
        frameListener = callback;
        return () => {
          if (frameListener === callback) frameListener = null;
        };
      },
      subscribeReset: () => () => {},
      prepare: () => Promise.resolve(),
      subscribeConnectionStatus(callback) {
        callback("connected");
        return () => {};
      },
    }),
  });

  // A product's client looks for the host on `window`.
  Object.defineProperty(globalThis, "window", { value: globalThis, enumerable: true });

  // Network APIs a worker does not get. Calling one throws an error that names it.
  class ApiUnavailableError extends Error {
    constructor(api) {
      super(`${api} is not available in a product worker`);
      this.name = "ApiUnavailableError";
    }
  }
  globalThis.ApiUnavailableError = ApiUnavailableError;
  for (const api of ["fetch", "WebSocket", "XMLHttpRequest", "EventSource"]) {
    globalThis[api] = function () {
      throw new ApiUnavailableError(api);
    };
  }
})();
