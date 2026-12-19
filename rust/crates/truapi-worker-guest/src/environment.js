// What a product worker's code finds on the global object. Captures the raw
// host bindings in this closure and removes them from the global object
// before any worker code runs.
(() => {
  const host = globalThis.__host;
  delete globalThis.__host;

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
      if (array.byteLength > 65536) {
        throw new RangeError("getRandomValues fills at most 65536 bytes");
      }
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
  globalThis.TextDecoder = class TextDecoder {
    get encoding() {
      return "utf-8";
    }
    decode(input) {
      return input === undefined ? "" : host.utf8Decode(asBytes(input));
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

  // Web APIs a worker does not get. Each is defined, so feature detection by
  // `typeof` still works. Using one throws an error that names it.
  class ApiUnavailableError extends Error {
    constructor(api) {
      super(`${api} is not available in a product worker`);
      this.name = "ApiUnavailableError";
    }
  }
  globalThis.ApiUnavailableError = ApiUnavailableError;
  const unavailableFunction = (api) =>
    function () {
      throw new ApiUnavailableError(api);
    };
  const unavailableObject = (api) =>
    new Proxy(
      {},
      {
        get() {
          throw new ApiUnavailableError(api);
        },
        set() {
          throw new ApiUnavailableError(api);
        },
      },
    );
  for (const api of ["fetch", "WebSocket", "XMLHttpRequest", "EventSource"]) {
    globalThis[api] = unavailableFunction(api);
  }
  for (const api of ["localStorage", "sessionStorage", "indexedDB", "document", "WebAssembly"]) {
    globalThis[api] = unavailableObject(api);
  }
})();
