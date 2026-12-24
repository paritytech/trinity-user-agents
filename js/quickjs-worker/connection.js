const timers = new Map();
let nextTimer = 1;
let receive;
let disconnect;
let closed;
const listeners = new Set();
const native = globalThis.__truapiConnect(
  (frame) => receive?.(frame),
  (id) => timers.get(id)?.(),
  (reason) => {
    closed = new Error(reason);
    disconnect?.(closed);
    for (const listener of listeners) listener("disconnected");
  },
);
delete globalThis.__truapiConnect;

function schedule(callback, delay, args, repeat) {
  if (typeof callback !== "function")
    throw new TypeError("Expected a callback");
  const ms = Math.max(0, delay | 0);
  let id;
  do {
    id = nextTimer;
    nextTimer = id === 0xffffffff ? 1 : id + 1;
  } while (timers.has(id));
  native.setTimer(id, ms);
  timers.set(id, () => {
    if (repeat) native.setTimer(id, ms);
    else timers.delete(id);
    callback(...args);
  });
  return id;
}

export function setTimeout(callback, delay, ...args) {
  return schedule(callback, delay, args, false);
}

export function setInterval(callback, delay, ...args) {
  return schedule(callback, delay, args, true);
}

export function clearTimeout(id) {
  if (timers.delete(id)) native.clearTimer(id);
}

export const provider = {
  postMessage(frame) {
    if (closed) throw closed;
    native.send(frame);
  },
  subscribe(callback) {
    receive = callback;
    return () => {
      if (receive === callback) receive = undefined;
    };
  },
  subscribeClose(callback) {
    if (closed) callback(closed);
    else disconnect = callback;
    return () => {
      if (disconnect === callback) disconnect = undefined;
    };
  },
};

export function productTransport(bootstrap) {
  return Object.freeze({
    postMessage: provider.postMessage,
    subscribe(callback) {
      // A product bundling its own SDK takes over the single frame channel.
      bootstrap.dispose();
      return provider.subscribe(callback);
    },
    subscribeReset: provider.subscribeClose,
    async prepare() {
      if (closed) throw closed;
    },
    subscribeConnectionStatus(listener) {
      listeners.add(listener);
      listener(closed ? "disconnected" : "connected");
      return () => listeners.delete(listener);
    },
  });
}
