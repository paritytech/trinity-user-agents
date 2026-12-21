// Events and cancellation, in JavaScript alone.
(() => {
  // What `EventTarget` needs of an event's private state while it dispatches one.
  let begin;
  let stopped;
  let finish;
  class Event {
    #type;
    #cancelable;
    #target = null;
    #current = null;
    #canceled = false;
    #stopped = false;
    static {
      begin = (event, target) => {
        event.#target = target;
        event.#current = target;
        event.#stopped = false;
      };
      stopped = (event) => event.#stopped;
      finish = (event) => {
        event.#current = null;
      };
    }
    constructor(type, options = {}) {
      this.#type = String(type);
      this.#cancelable = Boolean(options?.cancelable);
      this.timeStamp = performance.now();
    }
    get type() {
      return this.#type;
    }
    get target() {
      return this.#target;
    }
    get currentTarget() {
      return this.#current;
    }
    get cancelable() {
      return this.#cancelable;
    }
    get defaultPrevented() {
      return this.#canceled;
    }
    preventDefault() {
      if (this.#cancelable) this.#canceled = true;
    }
    stopPropagation() {}
    stopImmediatePropagation() {
      this.#stopped = true;
    }
  }
  class EventTarget {
    #listeners = new Map();
    addEventListener(type, callback, options) {
      if (callback === null || callback === undefined) return;
      const settings = typeof options === "object" && options !== null ? options : {};
      if (settings.signal?.aborted) return;
      const listeners = this.#listeners.get(String(type)) ?? [];
      if (listeners.some((listener) => listener.callback === callback)) return;
      listeners.push({ callback, once: Boolean(settings.once) });
      this.#listeners.set(String(type), listeners);
      settings.signal?.addEventListener("abort", () => this.removeEventListener(type, callback), { once: true });
    }
    removeEventListener(type, callback) {
      const listeners = this.#listeners.get(String(type));
      if (!listeners) return;
      this.#listeners.set(
        String(type),
        listeners.filter((listener) => listener.callback !== callback),
      );
    }
    dispatchEvent(event) {
      begin(event, this);
      const handler = { callback: this[`on${event.type}`], once: false };
      const listeners = this.#listeners.get(event.type) ?? [];
      for (const { callback, once } of typeof handler.callback === "function" ? [handler, ...listeners] : [...listeners]) {
        if (stopped(event)) break;
        if (once) this.removeEventListener(event.type, callback);
        try {
          if (typeof callback === "function") callback.call(this, event);
          else callback.handleEvent(event);
        } catch (error) {
          console.error(error);
        }
      }
      finish(event);
      return !event.defaultPrevented;
    }
  }

  let abort;
  class AbortSignal extends EventTarget {
    #aborted = false;
    #reason = undefined;
    onabort = null;
    static {
      abort = (signal, reason) => {
        if (signal.#aborted) return;
        signal.#aborted = true;
        signal.#reason = reason === undefined ? new DOMException("The operation was aborted", "AbortError") : reason;
        signal.dispatchEvent(new Event("abort"));
      };
    }
    static abort(reason) {
      const signal = new AbortSignal();
      abort(signal, reason);
      return signal;
    }
    static timeout(ms) {
      const signal = new AbortSignal();
      setTimeout(() => abort(signal, new DOMException("The operation timed out", "TimeoutError")), ms);
      return signal;
    }
    static any(signals) {
      const combined = new AbortSignal();
      for (const signal of signals) {
        if (signal.aborted) {
          abort(combined, signal.reason);
          break;
        }
        signal.addEventListener("abort", () => abort(combined, signal.reason), { once: true });
      }
      return combined;
    }
    get aborted() {
      return this.#aborted;
    }
    get reason() {
      return this.#reason;
    }
    throwIfAborted() {
      if (this.#aborted) throw this.#reason;
    }
  }

  class AbortController {
    #signal = new AbortSignal();
    get signal() {
      return this.#signal;
    }
    abort(reason) {
      abort(this.#signal, reason);
    }
  }

  Object.assign(globalThis, { Event, EventTarget, AbortSignal, AbortController });
})();
