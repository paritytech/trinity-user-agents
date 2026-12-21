// `URL` and `URLSearchParams`. The host bindings parse and serialise, so both follow
// the URL standard.
(() => {
  const host = globalThis.__host;

  let bind;
  class URLSearchParams {
    #pairs = [];
    #changed = null;
    static {
      // Ties the parameters to a URL's query, which every change is then written to.
      bind = (params, query, changed) => {
        params.#pairs = host.formParse(query);
        params.#changed = changed;
      };
    }
    constructor(init = "") {
      if (typeof init === "object" && init !== null) {
        if (typeof init[Symbol.iterator] === "function") {
          for (const pair of init) {
            const entry = [...pair];
            if (entry.length !== 2) throw new TypeError("each query pair needs a name and a value");
            this.#pairs.push([String(entry[0]), String(entry[1])]);
          }
        } else {
          for (const name of Object.keys(init)) this.#pairs.push([name, String(init[name])]);
        }
      } else {
        const query = String(init);
        this.#pairs = host.formParse(query.startsWith("?") ? query.slice(1) : query);
      }
    }
    #replace(pairs) {
      this.#pairs = pairs;
      this.#changed?.(this.toString());
    }
    get size() {
      return this.#pairs.length;
    }
    append(name, value) {
      this.#replace([...this.#pairs, [String(name), String(value)]]);
    }
    delete(name, value) {
      const matches = ([key, held]) => key === String(name) && (value === undefined || held === String(value));
      this.#replace(this.#pairs.filter((pair) => !matches(pair)));
    }
    get(name) {
      return this.#pairs.find(([key]) => key === String(name))?.[1] ?? null;
    }
    getAll(name) {
      return this.#pairs.filter(([key]) => key === String(name)).map(([, value]) => value);
    }
    has(name, value) {
      return this.#pairs.some(([key, held]) => key === String(name) && (value === undefined || held === String(value)));
    }
    set(name, value) {
      const first = this.#pairs.findIndex(([key]) => key === String(name));
      if (first === -1) return this.append(name, value);
      const kept = this.#pairs.filter(([key], index) => key !== String(name) || index === first);
      kept[kept.findIndex(([key]) => key === String(name))][1] = String(value);
      this.#replace(kept);
    }
    sort() {
      const byName = ([left], [right]) => (left < right ? -1 : left > right ? 1 : 0);
      this.#replace([...this.#pairs].sort(byName));
    }
    forEach(callback, thisArg) {
      for (const [name, value] of this.#pairs) callback.call(thisArg, value, name, this);
    }
    keys() {
      return this.#pairs.map(([name]) => name)[Symbol.iterator]();
    }
    values() {
      return this.#pairs.map(([, value]) => value)[Symbol.iterator]();
    }
    entries() {
      return this.#pairs.map((pair) => [...pair])[Symbol.iterator]();
    }
    [Symbol.iterator]() {
      return this.entries();
    }
    toString() {
      return host.formSerialize(this.#pairs);
    }
  }

  // `urlParse` and `urlSet` return a URL's parts under these names, or `undefined`
  // for what is not a URL.
  const PARTS = [
    "href",
    "origin",
    "protocol",
    "username",
    "password",
    "host",
    "hostname",
    "port",
    "pathname",
    "search",
    "hash",
  ];
  const parse = (input, base) => host.urlParse(String(input), base === undefined ? undefined : String(base));

  class URL {
    #parts;
    #params = null;
    static {
      for (const part of PARTS) {
        Object.defineProperty(URL.prototype, part, {
          enumerable: true,
          configurable: true,
          get() {
            return this.#parts[part];
          },
          set:
            part === "origin"
              ? undefined
              : function (value) {
                  this.#assign(part === "href" ? parse(value) : host.urlSet(this.href, part, String(value)));
                },
        });
      }
    }
    static canParse(input, base) {
      return parse(input, base) !== undefined;
    }
    static parse(input, base) {
      return URL.canParse(input, base) ? new URL(input, base) : null;
    }
    constructor(input, base) {
      this.#assign(parse(input, base));
    }
    #assign(parts) {
      if (parts === undefined) throw new TypeError("Invalid URL");
      this.#parts = parts;
      if (this.#params) this.#bindParams();
    }
    #bindParams() {
      bind(this.#params, this.search.slice(1), (query) => {
        this.#parts = host.urlSet(this.href, "search", query);
      });
    }
    get searchParams() {
      if (!this.#params) {
        this.#params = new URLSearchParams();
        this.#bindParams();
      }
      return this.#params;
    }
    toString() {
      return this.href;
    }
    toJSON() {
      return this.href;
    }
  }

  Object.assign(globalThis, { URL, URLSearchParams });
})();
