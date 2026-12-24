#!/usr/bin/env node
import {
  parseBuildNumber,
  publishBuild,
  remoteConfigClient,
} from "./lib/app-update-values.mjs";

/**
 * Publish a nightly's build number as the latest build in the Remote Config
 * value that drives the apps' update prompt, after the build can be installed:
 *
 *   REMOTE_CONFIG_PROJECT_ID=<project> REMOTE_CONFIG_ACCESS_TOKEN=<token> \
 *   APP_UPDATE_PLATFORM=<android|ios> APP_UPDATE_CONDITION='<condition name>' \
 *   BUILD_NUMBER=1121 node scripts/publish-app-update-values.mjs [--dry-run]
 *
 * The token belongs to a service account holding only Firebase Remote Config
 * Admin; the nightly workflows mint it through workload identity. `--dry-run`
 * asks the API to validate the updated template without publishing it.
 * docs/app-update-prompt.md describes the values and the one-time setup.
 */

const project = required("REMOTE_CONFIG_PROJECT_ID");
const accessToken = required("REMOTE_CONFIG_ACCESS_TOKEN");
const platform = required("APP_UPDATE_PLATFORM");
const condition = required("APP_UPDATE_CONDITION");
const buildNumber = required("BUILD_NUMBER");
const dryRun = process.argv.includes("--dry-run");

try {
  await publishBuild({
    remoteConfig: remoteConfigClient({ project, accessToken }),
    platform,
    condition,
    build: parseBuildNumber(buildNumber),
    dryRun,
  });
} catch (error) {
  console.log(`::error::publish-app-update-values: ${error.message}`);
  process.exit(1);
}

function required(name) {
  const value = process.env[name];
  if (!value) {
    console.log(`::error::publish-app-update-values: ${name} is not set`);
    process.exit(1);
  }
  return value;
}
