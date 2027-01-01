// `fetch` with `Headers`, `Request` and `Response`. A request leaves through the host
// bindings, and the guest completes it with the function this script evaluates to,
// which the worker's code cannot reach. What this
// script checks about a request is for the script's own benefit: the core checks again.
(() => {
  const host = globalThis.__host;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();

  const HEADER_NAME = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
  const headerName = (name) => {
    if (!HEADER_NAME.test(String(name))) throw new TypeError(`${name} is not a header name`);
    return String(name).toLowerCase();
  };
  const headerValue = (value) => {
    const trimmed = String(value).replace(/^[\t\n\r ]+|[\t\n\r ]+$/g, "");
    if (/[\0\n\r]/.test(trimmed)) throw new TypeError("a header value holds no line break");
    return trimmed;
  };

  class Headers {
    #values = new Map();
    constructor(init) {
      if (init === undefined || init === null) return;
      if (init instanceof Headers || typeof init[Symbol.iterator] === "function") {
        for (const pair of init) {
          const entry = [...pair];
          if (entry.length !== 2) throw new TypeError("each header needs a name and a value");
          this.append(entry[0], entry[1]);
        }
      } else {
        for (const name of Object.keys(init)) this.append(name, init[name]);
      }
    }
    append(name, value) {
      const key = headerName(name);
      this.#values.set(key, [...(this.#values.get(key) ?? []), headerValue(value)]);
    }
    set(name, value) {
      this.#values.set(headerName(name), [headerValue(value)]);
    }
    get(name) {
      return this.#values.get(headerName(name))?.join(", ") ?? null;
    }
    getSetCookie() {
      return [...(this.#values.get("set-cookie") ?? [])];
    }
    has(name) {
      return this.#values.has(headerName(name));
    }
    delete(name) {
      this.#values.delete(headerName(name));
    }
    forEach(callback, thisArg) {
      for (const [name, value] of this) callback.call(thisArg, value, name, this);
    }
    keys() {
      return [...this].map(([name]) => name)[Symbol.iterator]();
    }
    values() {
      return [...this].map(([, value]) => value)[Symbol.iterator]();
    }
    entries() {
      const names = [...this.#values.keys()].sort();
      return names.map((name) => [name, this.#values.get(name).join(", ")])[Symbol.iterator]();
    }
    [Symbol.iterator]() {
      return this.entries();
    }
  }

  // The bytes of a body, and the content type it implies when the caller named none.
  const bodyOf = (body) => {
    if (body === undefined || body === null) return { bytes: null, type: null };
    if (body instanceof ArrayBuffer) return { bytes: new Uint8Array(body.slice(0)), type: null };
    if (ArrayBuffer.isView(body)) {
      return { bytes: new Uint8Array(body.buffer, body.byteOffset, body.byteLength).slice(), type: null };
    }
    if (body instanceof URLSearchParams) {
      return { bytes: encoder.encode(body.toString()), type: "application/x-www-form-urlencoded;charset=UTF-8" };
    }
    return { bytes: encoder.encode(String(body)), type: "text/plain;charset=UTF-8" };
  };

  // What `Request` and `Response` share: a body that is read once.
  let copyBody;
  let adoptBody;
  class Body {
    #bytes;
    #used = false;
    constructor(bytes) {
      this.#bytes = bytes;
    }
    #take() {
      if (this.#used) throw new TypeError("the body was already read");
      this.#used = this.#bytes !== null;
      return this.#bytes ?? new Uint8Array(0);
    }
    get body() {
      return null;
    }
    get bodyUsed() {
      return this.#used;
    }
    async bytes() {
      return this.#take();
    }
    async arrayBuffer() {
      return this.#take().buffer;
    }
    async text() {
      return decoder.decode(this.#take());
    }
    async json() {
      return JSON.parse(decoder.decode(this.#take()));
    }
    static {
      // A copy for `clone()` and for the host, which leaves the body unread.
      copyBody = (body) => {
        if (body.#used) throw new TypeError("the body was already read");
        return body.#bytes === null ? null : body.#bytes.slice();
      };
      // Gives a body the bytes the host delivered, which no one else holds.
      adoptBody = (body, bytes) => {
        body.#bytes = bytes;
      };
    }
  }
  const withBody = (init, headers) => {
    const { bytes, type } = bodyOf(init);
    if (type !== null && !headers.has("content-type")) headers.set("content-type", type);
    return bytes;
  };

  const METHODS = ["DELETE", "GET", "HEAD", "OPTIONS", "POST", "PUT"];

  class Request extends Body {
    #url;
    #method;
    #headers;
    #signal;
    #options;
    constructor(input, init = {}) {
      const from = input instanceof Request ? input : null;
      const method = String(init.method ?? from?.method ?? "GET");
      const headers = new Headers(init.headers ?? from?.headers);
      const body = init.body !== undefined && init.body !== null ? withBody(init.body, headers) : from ? copyBody(from) : null;
      const upper = method.toUpperCase();
      const normalised = METHODS.includes(upper) ? upper : method;
      if (body !== null && (normalised === "GET" || normalised === "HEAD")) {
        throw new TypeError(`a ${normalised} request has no body`);
      }
      super(body);
      this.#url = from ? from.url : new URL(String(input)).href;
      this.#method = normalised;
      this.#headers = headers;
      this.#signal = init.signal ?? from?.signal ?? new AbortController().signal;
      this.#options = {
        mode: init.mode ?? from?.mode ?? "cors",
        credentials: init.credentials ?? from?.credentials ?? "same-origin",
        cache: init.cache ?? from?.cache ?? "default",
        redirect: init.redirect ?? from?.redirect ?? "follow",
        referrer: init.referrer ?? from?.referrer ?? "about:client",
        referrerPolicy: init.referrerPolicy ?? from?.referrerPolicy ?? "",
        keepalive: Boolean(init.keepalive ?? from?.keepalive),
      };
    }
    get url() {
      return this.#url;
    }
    get method() {
      return this.#method;
    }
    get headers() {
      return this.#headers;
    }
    get signal() {
      return this.#signal;
    }
    get mode() {
      return this.#options.mode;
    }
    get credentials() {
      return this.#options.credentials;
    }
    get cache() {
      return this.#options.cache;
    }
    get redirect() {
      return this.#options.redirect;
    }
    get referrer() {
      return this.#options.referrer;
    }
    get referrerPolicy() {
      return this.#options.referrerPolicy;
    }
    get keepalive() {
      return this.#options.keepalive;
    }
    clone() {
      return new Request(this);
    }
  }

  let received;
  class Response extends Body {
    #status;
    #statusText;
    #headers;
    #url = "";
    #redirected = false;
    #type = "default";
    static {
      // The response to a request the host made. A server may send a status or a
      // header that a script could not construct a response with.
      received = (response, requested) => {
        const made = new Response(null, { statusText: response.statusText });
        made.#status = response.status;
        for (const [name, value] of response.headers) {
          try {
            made.#headers.append(name, value);
          } catch {
            // A header the script could not have read is left out.
          }
        }
        if (response.body.byteLength > 0) adoptBody(made, response.body);
        made.#url = response.url;
        made.#redirected = response.url !== requested;
        made.#type = "basic";
        return made;
      };
    }
    static error() {
      const response = new Response(null, { status: 200 });
      response.#status = 0;
      response.#type = "error";
      return response;
    }
    static json(data, init = {}) {
      const headers = new Headers(init.headers);
      if (!headers.has("content-type")) headers.set("content-type", "application/json");
      return new Response(JSON.stringify(data), { ...init, headers });
    }
    constructor(body = null, init = {}) {
      const status = init.status === undefined ? 200 : Number(init.status);
      if (!Number.isInteger(status) || status < 200 || status > 599) {
        throw new RangeError(`${init.status} is not a response status`);
      }
      const headers = new Headers(init.headers);
      super(withBody(body, headers));
      this.#status = status;
      this.#statusText = String(init.statusText ?? "");
      this.#headers = headers;
    }
    get status() {
      return this.#status;
    }
    get ok() {
      return this.#status >= 200 && this.#status <= 299;
    }
    get statusText() {
      return this.#statusText;
    }
    get headers() {
      return this.#headers;
    }
    get url() {
      return this.#url;
    }
    get redirected() {
      return this.#redirected;
    }
    get type() {
      return this.#type;
    }
    clone() {
      const copy = new Response(copyBody(this), {
        status: this.#status === 0 ? 200 : this.#status,
        statusText: this.#statusText,
        headers: this.#headers,
      });
      copy.#status = this.#status;
      copy.#url = this.#url;
      copy.#redirected = this.#redirected;
      copy.#type = this.#type;
      return copy;
    }
  }

  const pending = new Map();
  let nextRequestId = 1;

  globalThis.fetch = (input, init) =>
    new Promise((resolve, reject) => {
      const request = new Request(input, init);
      if (request.redirect !== "follow") {
        throw new TypeError(`redirect: "${request.redirect}" is not supported, a redirect is always followed`);
      }
      const { signal } = request;
      if (signal.aborted) return reject(signal.reason);
      const id = nextRequestId++;
      const aborted = () => {
        pending.delete(id);
        reject(signal.reason);
      };
      signal.addEventListener("abort", aborted, { once: true });
      pending.set(id, { resolve, reject, url: request.url, settle: () => signal.removeEventListener("abort", aborted) });
      host.requestStart(id, request.method, request.url, [...request.headers], copyBody(request) ?? new Uint8Array(0));
    });

  const completeRequest = (id, response, failure) => {
    const request = pending.get(id);
    if (!request) return;
    pending.delete(id);
    request.settle();
    if (!response) return request.reject(new TypeError(`fetch failed: ${failure}`));
    try {
      request.resolve(received(response, request.url));
    } catch (error) {
      request.reject(new TypeError(`fetch failed: ${error}`));
    }
  };

  Object.assign(globalThis, { Headers, Request, Response });

  return completeRequest;
})();
