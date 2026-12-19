import { execSync } from "node:child_process";
import { resolve } from "node:path";
import { defineConfig } from "vite";

function revision(): string {
  try {
    const commit = execSync("git rev-parse --short=10 HEAD").toString().trim();
    const dirty = execSync("git status --porcelain --untracked-files=no")
      .toString()
      .trim();
    return dirty ? `${commit}-dirty` : commit;
  } catch {
    return "unknown";
  }
}

export default defineConfig({
  root: "worker",
  define: {
    __PLAYGROUND_REVISION__: JSON.stringify(revision()),
    // A development build for a conversation between two devices names the
    // relay on the developer's machine. Without it the conversation room is
    // left out of the bundle.
    __PLAYGROUND_PEER_RELAY__: JSON.stringify(
      process.env.PLAYGROUND_PEER_RELAY ?? "",
    ),
    // `product` makes the worker keep the messages of its conversation room.
    __PLAYGROUND_PEER_STORE__: JSON.stringify(
      process.env.PLAYGROUND_PEER_STORE ?? "",
    ),
  },
  build: {
    outDir: resolve("out/worker"),
    emptyOutDir: true,
    lib: {
      entry: "index.ts",
      formats: ["es"],
      fileName: "index",
    },
  },
});
