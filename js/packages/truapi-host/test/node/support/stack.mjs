import { readFileSync } from "node:fs";

const stacks = new URL("../../../../../../stacks/", import.meta.url);

/**
 * The stack a host build bundles under `stacks/<build>.build.json`: that
 * config and the signed copy it names, in the repository's `stacks/`.
 */
export function bundledStack(build) {
  const config = readFileSync(new URL(`${build}.build.json`, stacks));
  const { name } = JSON.parse(config.toString("utf8"));
  return {
    config: new Uint8Array(config),
    descriptor: new Uint8Array(readFileSync(new URL(`${name}.json`, stacks))),
  };
}
