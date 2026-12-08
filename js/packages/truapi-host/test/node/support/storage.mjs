export function memoryStorage() {
  const entries = new Map();
  return {
    tagsWritten: () => [...entries.keys()].map((key) => JSON.parse(key).tag),
    coreStorage: {
      async readCoreStorage(key) {
        return entries.get(JSON.stringify(key));
      },
      async writeCoreStorage(key, value) {
        entries.set(JSON.stringify(key), value);
      },
      async clearCoreStorage(key) {
        entries.delete(JSON.stringify(key));
      },
      async compareExchangeCoreStorage(key, expected, replacement) {
        const slot = JSON.stringify(key);
        const current = entries.get(slot);
        if (
          current === undefined
            ? expected !== undefined
            : expected === undefined ||
              current.length !== expected.length ||
              current.some((byte, index) => byte !== expected[index])
        ) return false;
        entries.set(slot, replacement.slice());
        return true;
      },
      coreStorageChanged() {},
    },
  };
}

export const productStorage = {
  async read() {
    return undefined;
  },
  async write() {},
  async clear() {},
  subscribeStorage() {
    return {
      [Symbol.asyncIterator]: () => ({ next: () => new Promise(() => {}) }),
    };
  },
};
