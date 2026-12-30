function memoryStore() {
  const entries = new Map();
  const read = async (key) => entries.get(JSON.stringify(key));
  const write = async (key, value) => {
    entries.set(JSON.stringify(key), value);
  };
  const clear = async (key) => {
    entries.delete(JSON.stringify(key));
  };
  return {
    tagsWritten: () => [...entries.keys()].map((key) => JSON.parse(key).tag),
    read,
    write,
    clear,
  };
}

export function memoryStorage() {
  const settings = memoryStore();
  const secrets = memoryStore();
  return {
    tagsWritten: () => ({
      settings: settings.tagsWritten(),
      secrets: secrets.tagsWritten(),
    }),
    settingsStorage: {
      readSetting: settings.read,
      writeSetting: settings.write,
      clearSetting: settings.clear,
    },
    secretStorage: {
      readSecret: secrets.read,
      writeSecret: secrets.write,
      clearSecret: secrets.clear,
    },
  };
}
