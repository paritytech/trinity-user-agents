import assert from "node:assert/strict";
import test from "node:test";

import {
  LATEST_BUILD,
  MINIMUM_BUILD,
  assertOnlyBuildsChanged,
  parseBuildNumber,
  publishBuild,
  remoteConfigClient,
  rotateBuilds,
} from "./app-update-values.mjs";

const nightly = "Android nightly";

/**
 * A template shaped like the shared project's: production settings and a
 * rollout sit next to the update values, so a rotation that touched anything
 * but its own condition's two values would show up in the comparisons.
 */
function template({ minimum, latest, grouped = false } = {}) {
  const conditionalValues = (value) =>
    value === undefined ? {} : { [nightly]: { value } };
  const updateParameters = {
    [MINIMUM_BUILD]: {
      defaultValue: { value: "0" },
      conditionalValues: {
        ...conditionalValues(minimum),
        "iOS nightly": { value: "900" },
      },
      valueType: "NUMBER",
    },
    [LATEST_BUILD]: {
      defaultValue: { value: "0" },
      conditionalValues: {
        ...conditionalValues(latest),
        "iOS nightly": { value: "901" },
      },
      valueType: "NUMBER",
    },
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
      { name: nightly, expression: "app.id == '1:1:android:nightly'" },
      { name: "iOS nightly", expression: "app.id == '1:1:ios:nightly'" },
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

test("a new nightly becomes the latest build and the previous latest the minimum", () => {
  const rotation = rotateBuilds(template({ minimum: "1110", latest: "1120" }), {
    condition: nightly,
    build: 1121,
  });

  assert.deepEqual(rotation, {
    changed: true,
    minimum: 1120,
    latest: 1121,
    template: template({ minimum: "1120", latest: "1121" }),
  });
});

test("the values of a parameter group rotate in place", () => {
  const rotation = rotateBuilds(
    template({ minimum: "1110", latest: "1120", grouped: true }),
    {
      condition: nightly,
      build: 1121,
    },
  );

  assert.deepEqual(
    rotation.template,
    template({ minimum: "1120", latest: "1121", grouped: true }),
  );
});

// A rerun of an older night, or a late build, must not unblock testers who
// were told to move on.
for (const build of [1120, 1119]) {
  test(`build ${build} at or below the latest changes nothing`, () => {
    const current = template({ minimum: "1110", latest: "1120" });

    assert.deepEqual(rotateBuilds(current, { condition: nightly, build }), {
      changed: false,
      minimum: 1110,
      latest: 1120,
      template: current,
    });
  });
}

// Someone raised the minimum by hand to force a fix out; a nightly must not undo it.
test("a minimum raised by hand above the latest is kept", () => {
  const rotation = rotateBuilds(template({ minimum: "1125", latest: "1120" }), {
    condition: nightly,
    build: 1121,
  });

  assert.deepEqual(
    rotation.template,
    template({ minimum: "1125", latest: "1121" }),
  );
});

test("the first nightly for a condition writes both values", () => {
  const rotation = rotateBuilds(template(), {
    condition: nightly,
    build: 1121,
  });

  assert.deepEqual(
    rotation.template,
    template({ minimum: "0", latest: "1121" }),
  );
});

// The apps read anything that is not a whole number as no threshold, so CI does too.
test("a stored value that is not a whole number counts as zero", () => {
  const rotation = rotateBuilds(template({ minimum: "abc", latest: "7.0" }), {
    condition: nightly,
    build: 1121,
  });

  assert.deepEqual(
    rotation.template,
    template({ minimum: "0", latest: "1121" }),
  );
});

test("a condition the template does not define is refused", () => {
  assert.throws(
    () => rotateBuilds(template(), { condition: "Unknown app", build: 1121 }),
    /condition "Unknown app" is not defined/,
  );
});

test("a template without the update parameters is refused", () => {
  const current = template();
  delete current.parameters[LATEST_BUILD];

  assert.throws(
    () => rotateBuilds(current, { condition: nightly, build: 1121 }),
    new RegExp(`parameter "${LATEST_BUILD}" is not defined`),
  );
});

// Writing a plain value over a rollout or experiment would end it.
test("a value Firebase manages for the condition is refused", () => {
  const current = template({ minimum: "1110", latest: "1120" });
  current.parameters[LATEST_BUILD].conditionalValues[nightly] = {
    rolloutValue: { rolloutId: "rollout_2", value: "1200", percent: 10 },
  };

  assert.throws(
    () => rotateBuilds(current, { condition: nightly, build: 1121 }),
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

test("the guard accepts a change to the condition's update values only", () => {
  const before = template({ minimum: "1110", latest: "1120" });

  assert.doesNotThrow(() =>
    assertOnlyBuildsChanged(
      before,
      template({ minimum: "1120", latest: "1121" }),
      nightly,
    ),
  );
});

test("the guard accepts the condition's update values inside a parameter group", () => {
  const before = template({ minimum: "1110", latest: "1120", grouped: true });

  assert.doesNotThrow(() =>
    assertOnlyBuildsChanged(
      before,
      template({ minimum: "1120", latest: "1121", grouped: true }),
      nightly,
    ),
  );
});

test("the guard refuses a reordered condition list", () => {
  const before = template({ minimum: "1110", latest: "1120" });
  const after = template({ minimum: "1120", latest: "1121" });
  after.conditions.reverse();

  assert.throws(
    () => assertOnlyBuildsChanged(before, after, nightly),
    /conditions\.0\.name/,
  );
});

test("the guard refuses a change to another parameter", () => {
  const before = template({ minimum: "1110", latest: "1120" });
  const after = template({ minimum: "1120", latest: "1121" });
  after.parameters.chains.defaultValue.value = "{}";

  assert.throws(
    () => assertOnlyBuildsChanged(before, after, nightly),
    /parameters\.chains\.defaultValue\.value/,
  );
});

test("the guard refuses a change to another condition's update values", () => {
  const before = template({ minimum: "1110", latest: "1120" });
  const after = structuredClone(before);
  after.parameters[LATEST_BUILD].conditionalValues["iOS nightly"].value = "902";

  assert.throws(
    () => assertOnlyBuildsChanged(before, after, nightly),
    /iOS nightly/,
  );
});

test("the guard refuses a change to the default value", () => {
  const before = template({ minimum: "1110", latest: "1120" });
  const after = structuredClone(before);
  after.parameters[MINIMUM_BUILD].defaultValue.value = "1121";

  assert.throws(
    () => assertOnlyBuildsChanged(before, after, nightly),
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

test("publishing validates, then publishes the rotated template against the same etag", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [template({ minimum: "1110", latest: "1120" })],
  });

  await publishBuild({
    remoteConfig,
    condition: nightly,
    build: 1121,
    log: quiet,
  });

  const published = {
    ...template({ minimum: "1120", latest: "1121" }),
    version: { description: "Nightly build 1121 for Android nightly" },
  };
  assert.deepEqual(remoteConfig.calls, [
    "GET etag-1",
    { put: "validate", etag: "etag-1", body: published },
    { put: "publish", etag: "etag-1", body: published },
  ]);
});

test("a template that is already current is not published", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [template({ minimum: "1110", latest: "1121" })],
  });

  await publishBuild({
    remoteConfig,
    condition: nightly,
    build: 1121,
    log: quiet,
  });

  assert.deepEqual(remoteConfig.calls, ["GET etag-1"]);
});

test("a dry run validates without publishing", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [template({ minimum: "1110", latest: "1120" })],
  });

  await publishBuild({
    remoteConfig,
    condition: nightly,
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
test("a version conflict re-reads the template and rotates the newer one", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [
      template({ minimum: "1110", latest: "1120" }),
      template({ minimum: "1125", latest: "1120" }),
    ],
    answers: [
      { status: 200, body: "{}" },
      { status: 409, body: "conflict" },
    ],
  });

  await publishBuild({
    remoteConfig,
    condition: nightly,
    build: 1121,
    log: quiet,
  });

  const lastPublish = remoteConfig.calls.at(-1);
  assert.deepEqual(lastPublish, {
    put: "publish",
    etag: "etag-2",
    body: {
      ...template({ minimum: "1125", latest: "1121" }),
      version: { description: "Nightly build 1121 for Android nightly" },
    },
  });
});

test("a 400 naming a version mismatch also counts as a conflict", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [template({ minimum: "1110", latest: "1120" })],
    answers: [
      { status: 400, body: '{"error":{"message":"Version mismatch"}}' },
    ],
  });

  await publishBuild({
    remoteConfig,
    condition: nightly,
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
    templates: [template({ minimum: "1110", latest: "1120" })],
    answers: [conflict, conflict, conflict],
  });

  await assert.rejects(
    publishBuild({ remoteConfig, condition: nightly, build: 1121, log: quiet }),
    /changed during each of 3 attempts/,
  );
  assert.equal(
    remoteConfig.calls.filter((call) => call.put === "publish").length,
    0,
  );
});

test("a rejected validation is reported and nothing is published", async () => {
  const remoteConfig = fakeRemoteConfig({
    templates: [template({ minimum: "1110", latest: "1120" })],
    answers: [{ status: 400, body: '{"error":{"message":"Invalid value"}}' }],
  });

  await assert.rejects(
    publishBuild({ remoteConfig, condition: nightly, build: 1121, log: quiet }),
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
