const timers = new Map();
let nextTimer = 1;
let receive;
let closed;
const native = globalThis.__truapiConnect(
  (frame) => receive?.(frame),
  (id) => {
    const callback = timers.get(id);
    timers.delete(id);
    callback?.();
  },
  (reason) => closed?.(new Error(reason)),
);
delete globalThis.__truapiConnect;

export function setTimeout(callback, delay) {
  let id;
  do {
    id = nextTimer;
    nextTimer = id === 0xffffffff ? 1 : id + 1;
  } while (timers.has(id));
  native.setTimer(id, delay);
  timers.set(id, callback);
  return id;
}

export function clearTimeout(id) {
  if (timers.delete(id)) native.clearTimer(id);
}

export const provider = {
  postMessage(frame) {
    native.send(frame);
  },
  subscribe(callback) {
    receive = callback;
    return () => {
      receive = undefined;
    };
  },
  subscribeClose(callback) {
    closed = callback;
    return () => {
      closed = undefined;
    };
  },
  dispose() {
    receive = undefined;
    closed = undefined;
    for (const id of timers.keys()) clearTimeout(id);
  },
};
