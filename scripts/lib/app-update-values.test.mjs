import assert from "node:assert/strict";
import test from "node:test";

import {
  assertOnlyLatestBuildChanged,
  latestBuildKey,
  parseBuildNumber,
  publishBuild,
  raiseLatestBuild,
  remoteConfigClient,
} from "./app-update-values.mjs";

const nightly = "Common nightly - signal";
const store = "Common release - signal";
const android = { platform: "android", condition: nightly };
const androidMinimumKey = "app_update_minimum_build_android";
const androidLatestKey = latestBuildKey("android");
const iosLatestKey = latestBuildKey("ios");

/**
 * A template shaped like the shared project's. Both platforms keep their
 * values under the same conditions, and a minimum set by hand, other settings
 * and a rollout sit next to them, so a publish that touched anything but its
 * own platform's latest build for its condition would show up in the
 * comparisons.
 */
function template({ latest, iosLatest = "901", grouped = false } = {}) {
  const buildParameter = (nightlyValue, storeValue) => ({
    defaultValue: { value: "0" },
    conditionalValues: {
      ...(nightlyValue !== undefined && { [nightly]: { value: nightlyValue } }),
      [store]: { value: storeValue },
    },
    valueType: "NUMBER",
  });
  const updateParameters = {
    [androidMinimumKey]: buildParameter("1100", "500"),
    [androidLatestKey]: buildParameter(latest, "501"),
    app_update_minimum_build_ios: buildParameter("900", "40"),
    [iosLatestKey]: buildParameter(iosLatest, "41"),
  };
  const productionParameters = {
    chains: {
      defaultValue: { value: '{"relay":"wss://example.invalid"}' },
      conditionalValues: {
        [nightly]: { value: '{"relay":"wss://nightly.invalid"}' },
      },
      valueType: "JSON",
    },
    collectibles_enabled: {
      defaultValue: {
        rolloutValue: { rolloutId: "rollout_1", value: "true", percent: 20 },
      },
      valueType: "BOOLEAN",
    },
  };
  return {
    conditions: [
      {
        name: nightly,
        expression: "app.customSignal['environment'] == 'nightly'",
      },
      {
        name: store,
        expression: "app.customSignal['environment'] == 'release'",
      },
    ],
    parameters: grouped
      ? productionParameters
      : { ...productionParameters, ...updateParameters },
    ...(grouped && {
      parameterGroups: { "App update": { parameters: updateParameters } },
    }),
    version: { versionNumber: "42", updateTime: "2026-12-14T22:00:00Z" },
  };
}

// Blocking testers is a decision made by hand, so a nightly only ever asks.
test("a new nightly becomes the latest build and leaves the minimum alone", () => {
  const update = raiseLatestBuild(template({ latest: "1120" }), {
    ...android,
    build: 1121,
  });

  assert.deepEqual(update, {
    changed: true,
    latest: 1121,
    template: template({ latest: "1121" }),
  });
});

test("an iOS nightly raises the iOS latest build and leaves Android's alone", () => {
  const update = raiseLatestBuild(template({ latest: "1120" }), {
    platform: "ios",
    condition: nightly,
    build: 902,
  });

  assert.deepEqual(
    update.template,
    template({ latest: "1120", iosLatest: "902" }),
  );
});

test("a platform no app reads keys for is refused", () => {
  assert.throws(
    () => latestBuildKey("windows"),
    /platform must be android or ios/,
  );
});

test("the latest build of a parameter group is raised in place", () => {
  const update = raiseLatestBuild(template({ latest: "1120", grouped: true }), {
    ...android,
    build: 1121,
  });

  assert.deepEqual(
    update.template,
    template({ latest: "1121", grouped: true }),
  );
});

// A rerun of an older night, or a late build, must not stop prompting testers
// who were told to move on.
for (const build of [1120, 1119]) {
  test(`build ${build} at or below the latest changes nothing`, () => {
    const current = template({ latest: "1120" });

    assert.deepEqual(raiseLatestBuild(current, { ...android, build }), {
      changed: false,
      latest: 1120,
      template: current,
    });
  });
}

test("the first nightly for a condition writes the latest build", () => {
  const update = raiseLatestBuild(template(), { ...android, build: 1121 });

  assert.deepEqual(update.template, template({ latest: "1121" }));
});

// The apps read anything that is not a whole number as no threshold, so CI does too.
test("a stored value that is not a whole number counts as zero", () => {
  const update = raiseLatestBuild(template({ latest: "7.0" }), {
    ...android,
    build: 1121,
  });

  assert.deepEqual(update.template, template({ latest: "1121" }));
});

test("a condition the template does not define is refused", () => {
  assert.throws(
    () =>
      raiseLatestBuild(template(), {
        platform: "android",
        condition: "Unknown condition",
        build: 1121,
      }),
    /condition "Unknown condition" is not defined/,
  );
});

test("a template without the latest build parameter is refused", () => {
  const current = template();
  delete current.parameters[androidLatestKey];

  assert.throws(
    () => raiseLatestBuild(current, { ...android, build: 1121 }),
    /parameter "app_update_latest_build_android" is not defined/,
  );
});

// Writing a plain value over a rollout or experiment would end it.
test("a value Firebase manages for the condition is refused", () => {
  const current = template({ latest: "1120" });
  current.parameters[androidLatestKey].conditionalValues[nightly] = {
    rolloutValue: { rolloutId: "rollout_2", value: "1200", percent: 10 },
  };

  assert.throws(
    () => raiseLatestBuild(current, { ...android, build: 1121 }),
    /is not a plain value/,
  );
});

for (const text of ["", "abc", "12.5", "-3", "0"]) {
  test(`build number ${JSON.stringify(text)} is refused`, () => {
    assert.throws(() => parseBuildNumber(text), /positive whole number/);
  });
}

test("a build number is read as an integer", () => {
  assert.equal(parseBuildNumber(" 1121\n"), 1121);
});

test("the guard accepts a change to the condition's latest build only", () => {
  assert.doesNotThrow(() =>
    assertOnlyLatestBuildChanged(
      template({ latest: "1120" }),
      template({ latest: "1121" }),
      android,
    ),
  );
});

test("the guard accepts the condition's latest build inside a parameter group", () => {
  assert.doesNotThrow(() =>
    assertOnlyLatestBuildChanged(
      template({ latest: "1120", grouped: true }),
      template({ latest: "1121", grouped: true }),
      android,
    ),
  );
});

// Only a person decides to block testers, so a publish must never carry a
// change to the minimum.
test("the guard refuses a change to the minimum", () => {
  const before = template({ latest: "1120" });
  const after = template({ latest: "1121" });
  after.parameters[androidMinimumKey].conditionalValues[nightly].value = "1120";

  assert.throws(
    () => assertOnlyLatestBuildChanged(before, after, android),
    /app_update_minimum_build_android/,
  );
});

test("the guard refuses a reordered condition list", () => {
  const before = template({ latest: "1120" });
  const after = template({ latest: "1121" });
  after.conditions.reverse();

  assert.throws(
    () => assertOnlyLatestBuildChanged(before, after, android),
    /conditions\.0\.name/,
  );
});

test("the guard refuses a change to another parameter", () => {
  const before = template({ latest: "1120" });
  const after = template({ latest: "1121" });
  after.parameters.chains.defaultValue.value = "{}";

  assert.throws(
    () => assertOnlyLatestBuildChanged(before, after, android),
    /parameters\.chains\.defaultValue\.value/,
  );
});

test("the guard refuses a change to another condition's latest build", () => {
  const before = template({ latest: "1120" });
  const after = structuredClone(before);
  after.parameters[androidLatestKey].conditionalValues[store].value = "502";

  assert.throws(
    () => assertOnlyLatestBuildChanged(before, after, android),
    /Common release - signal/,
  );
});

// Both platforms' values sit under the same condition, so the key names are
// all that keeps an Android nightly from moving the build iOS testers get.
test("the guard refuses a change to the other platform's latest build", () => {
  const before = template({ latest: "1120" });
  const after = template({ latest: "1120", iosLatest: "902" });

  assert.throws(
    () => assertOnlyLatestBuildChanged(before, after, android),
    /app_update_latest_build_ios/,
  );
});

test("the guard refuses a change to the default value", () => {
  const before = template({ latest: "1120" });
  const after = structuredClone(before);
  after.parameters[androidLatestKey].defaultValue.value = "1121";

  assert.throws(
    () => assertOnlyLatestBuildChanged(before, after, android),
    /defaultValue/,
  );
});

/**
 * Fake Remote Config endpoint. `templates` are served by successive GETs with
 * etags "etag-1", "etag-2", ...; `answers` are the statuses of successive PUTs.
 */
function fakeRemoteConfig({ templates, answers = [] }) {
  const calls = [];
  let gets = 0;
  return {
    calls,
    get() {
      const served = templates[Math.min(gets, templates.length - 1)];
      gets += 1;
      calls.push(`GET etag-${gets}`);
      return Promise.resolve({
        template: structuredClone(served),
        etag: `etag-${gets}`,
      });
    },
    put(body, etag, { validateOnly }) {
      calls.push({ put: validateOnly ? "validate" : "publish", etag, body });
      return Promise.resolve(answers.shift() ?? { status: 200, body: "{}" });
    },
  };
}

const quiet = () => {};

test("publishing validates, then publishes the updated template against the same etag", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [template({ latest: "1120" })],
  });

  await publishBuild({
    remoteConfig,
    ...android,
    build: 1121,
    log: quiet,
  });

  const published = {
    ...template({ latest: "1121" }),
    version: {
      description: "Nightly android build 1121 for Common nightly - signal",
    },
  };
  assert.deepEqual(remoteConfig.calls, [
    "GET etag-1",
    { put: "validate", etag: "etag-1", body: published },
    { put: "publish", etag: "etag-1", body: published },
  ]);
});

test("a template that is already current is not published", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [template({ latest: "1121" })],
  });

  await publishBuild({
    remoteConfig,
    ...android,
    build: 1121,
    log: quiet,
  });

  assert.deepEqual(remoteConfig.calls, ["GET etag-1"]);
});

test("a dry run validates without publishing", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [template({ latest: "1120" })],
  });

  await publishBuild({
    remoteConfig,
    ...android,
    build: 1121,
    dryRun: true,
    log: quiet,
  });

  assert.deepEqual(
    remoteConfig.calls.map((call) => call.put ?? call),
    ["GET etag-1", "validate"],
  );
});

// Someone edited the template in the console between our read and our write.
test("a version conflict re-reads the template and updates the newer one", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [
      template({ latest: "1120" }),
      template({ latest: "1120", iosLatest: "905" }),
    ],
    answers: [
      { status: 200, body: "{}" },
      { status: 409, body: "conflict" },
    ],
  });

  await publishBuild({
    remoteConfig,
    ...android,
    build: 1121,
    log: quiet,
  });

  const lastPublish = remoteConfig.calls.at(-1);
  assert.deepEqual(lastPublish, {
    put: "publish",
    etag: "etag-2",
    body: {
      ...template({ latest: "1121", iosLatest: "905" }),
      version: {
        description: "Nightly android build 1121 for Common nightly - signal",
      },
    },
  });
});

test("a 400 naming a version mismatch also counts as a conflict", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [template({ latest: "1120" })],
    answers: [
      { status: 400, body: '{"error":{"message":"Version mismatch"}}' },
    ],
  });

  await publishBuild({
    remoteConfig,
    ...android,
    build: 1121,
    log: quiet,
  });

  assert.deepEqual(
    remoteConfig.calls.map((call) => call.put ?? call),
    ["GET etag-1", "validate", "GET etag-2", "validate", "publish"],
  );
});

test("conflicts on every attempt fail after three", async () => {
  const conflict = { status: 409, body: "conflict" };
  const remoteConfig = fakeRemoteConfig({
    templates: [template({ latest: "1120" })],
    answers: [conflict, conflict, conflict],
  });

  await assert.rejects(
    publishBuild({ remoteConfig, ...android, build: 1121, log: quiet }),
    /changed during each of 3 attempts/,
  );
  assert.equal(
    remoteConfig.calls.filter((call) => call.put === "publish").length,
    0,
  );
});

test("a rejected validation is reported and nothing is published", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [template({ latest: "1120" })],
    answers: [{ status: 400, body: '{"error":{"message":"Invalid value"}}' }],
  });

  await assert.rejects(
    publishBuild({ remoteConfig, ...android, build: 1121, log: quiet }),
    /validating the template failed with 400: .*Invalid value/,
  );
  assert.equal(
    remoteConfig.calls.filter((call) => call.put === "publish").length,
    0,
  );
});

/**
 * A fetch that records each request and answers from `responses` in turn,
 * so the tests see exactly what reaches the Remote Config API.
 */
function recordingFetch(responses) {
  const requests = [];
  const fetch = (url, { method = "GET", headers, body }) => {
    requests.push({ url, method, headers, body });
    return Promise.resolve(responses.shift());
  };
  return { fetch, requests };
}

const endpoint =
  "https://firebaseremoteconfig.googleapis.com/v1/projects/test-project/remoteConfig";

test("the client reads the template with the etag the API returns", async () => {
  const { fetch, requests } = recordingFetch([
    new Response('{"conditions":[]}', { headers: { etag: "etag-7" } }),
  ]);
  const client = remoteConfigClient({
    project: "test-project",
    accessToken: "token",
    fetch,
  });

  const read = await client.get();

  assert.deepEqual(
    { read, requests },
    {
      read: { template: { conditions: [] }, etag: "etag-7" },
      requests: [
        {
          url: endpoint,
          method: "GET",
          headers: { Authorization: "Bearer token", "Accept-Encoding": "gzip" },
          body: undefined,
        },
      ],
    },
  );
});

// Without an etag the write could not be made conditional on the read.
test("the client refuses a read without an etag", async () => {
  const { fetch } = recordingFetch([new Response("{}")]);
  const client = remoteConfigClient({
    project: "test-project",
    accessToken: "token",
    fetch,
  });

  await assert.rejects(client.get(), /returned no etag/);
});

test("the client reports a failed read", async () => {
  const { fetch } = recordingFetch([
    new Response("permission denied", { status: 403 }),
  ]);
  const client = remoteConfigClient({
    project: "test-project",
    accessToken: "token",
    fetch,
  });

  await assert.rejects(client.get(), /failed with 403: permission denied/);
});

// If-Match makes the API refuse a template someone edited after the read.
test("the client validates, then publishes, against the etag it read", async () => {
  const { fetch, requests } = recordingFetch([
    new Response("{}"),
    new Response("{}"),
  ]);
  const client = remoteConfigClient({
    project: "test-project",
    accessToken: "token",
    fetch,
  });
  const body = { conditions: [] };

  const answers = [
    await client.put(body, "etag-7", { validateOnly: true }),
    await client.put(body, "etag-7", { validateOnly: false }),
  ];

  const headers = {
    Authorization: "Bearer token",
    "Accept-Encoding": "gzip",
    "Content-Type": "application/json; UTF-8",
    "If-Match": "etag-7",
  };
  assert.deepEqual(
    { answers, requests },
    {
      answers: [
        { status: 200, body: "{}" },
        { status: 200, body: "{}" },
      ],
      requests: [
        {
          url: `${endpoint}?validateOnly=true`,
          method: "PUT",
          headers,
          body: '{"conditions":[]}',
        },
        { url: endpoint, method: "PUT", headers, body: '{"conditions":[]}' },
      ],
    },
  );
});
