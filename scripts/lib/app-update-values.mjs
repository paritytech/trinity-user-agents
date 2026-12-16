/**
 * Move a platform's update-prompt builds for a Remote Config condition to a
 * new nightly.
 *
 * Each app compares its build number with two values of its own platform:
 * below `app_update_minimum_build_<platform>` it blocks, below
 * `app_update_latest_build_<platform>` it offers the update. Each nightly makes
 * the previous latest the minimum and itself the latest, so a tester one night
 * behind is asked and two nights behind is blocked. Values only ever rise: a
 * rerun or a late build changes nothing, and a minimum raised by hand stays.
 *
 * The conditions tell nightly from store builds, not iOS from Android, which
 * is why each platform has keys of its own. The template these values live in
 * also carries every other setting the apps read, and the API only publishes
 * whole templates, so every publish is checked to change nothing but the
 * platform's two values for the condition.
 *
 * Consumed by `scripts/publish-app-update-values.mjs`; unit-tested in
 * `app-update-values.test.mjs` with a fake Remote Config endpoint.
 */

const PLATFORMS = ["android", "ios"];

const WHOLE_NUMBER = /^\d+$/;

export function parseBuildNumber(text) {
  const trimmed = text.trim();
  const build = WHOLE_NUMBER.test(trimmed) ? Number(trimmed) : 0;
  if (build <= 0) {
    throw new Error(
      `build number must be a positive whole number, got ${JSON.stringify(text)}`,
    );
  }
  return build;
}

/** The Remote Config parameters the `platform` app reads its builds from. */
export function buildKeys(platform) {
  if (!PLATFORMS.includes(platform)) {
    throw new Error(
      `platform must be ${PLATFORMS.join(" or ")}, got ${JSON.stringify(platform)}`,
    );
  }
  return {
    minimum: `app_update_minimum_build_${platform}`,
    latest: `app_update_latest_build_${platform}`,
  };
}

/**
 * The template with `build` as the platform's latest build for the condition
 * and the previous latest as its minimum, or the template unchanged when
 * `build` is not newer.
 */
export function rotateBuilds(template, { platform, condition, build }) {
  if (!template.conditions?.some(({ name }) => name === condition)) {
    throw new Error(`condition "${condition}" is not defined in the template`);
  }

  const keys = buildKeys(platform);
  const rotated = structuredClone(template);
  const minimumParameter = findParameter(rotated, keys.minimum);
  const latestParameter = findParameter(rotated, keys.latest);
  const minimum = storedBuild(minimumParameter, keys.minimum, condition);
  const latest = storedBuild(latestParameter, keys.latest, condition);

  if (build <= latest) {
    return { changed: false, minimum, latest, template };
  }

  const raisedMinimum = Math.max(minimum, latest);
  minimumParameter.conditionalValues = {
    ...minimumParameter.conditionalValues,
    [condition]: { value: String(raisedMinimum) },
  };
  latestParameter.conditionalValues = {
    ...latestParameter.conditionalValues,
    [condition]: { value: String(build) },
  };
  return {
    changed: true,
    minimum: raisedMinimum,
    latest: build,
    template: rotated,
  };
}

export function assertOnlyBuildsChanged(
  before,
  after,
  { platform, condition },
) {
  const allowed = Object.values(buildKeys(platform)).flatMap((key) => [
    ["parameters", key, "conditionalValues", condition],
    ...Object.keys(before.parameterGroups ?? {}).map((group) => [
      "parameterGroups",
      group,
      "parameters",
      key,
      "conditionalValues",
      condition,
    ]),
  ]);
  const unexpected = differences(
    withoutVersion(before),
    withoutVersion(after),
  ).filter((path) => !allowed.some((prefix) => startsWith(path, prefix)));
  if (unexpected.length > 0) {
    throw new Error(
      `refusing to publish changes outside the update values: ${unexpected.map((path) => path.join(".")).join(", ")}`,
    );
  }
}

/**
 * The Remote Config REST endpoint for `project`, in the shape `publishBuild`
 * takes.
 */
export function remoteConfigClient({
  project,
  accessToken,
  fetch = globalThis.fetch,
  timeoutMs = 30_000,
}) {
  const endpoint = `https://firebaseremoteconfig.googleapis.com/v1/projects/${encodeURIComponent(project)}/remoteConfig`;
  // Remote Config returns the etag only to requests that accept gzip.
  const headers = {
    Authorization: `Bearer ${accessToken}`,
    "Accept-Encoding": "gzip",
  };

  return {
    async get() {
      const response = await fetch(endpoint, {
        headers,
        signal: AbortSignal.timeout(timeoutMs),
      });
      if (!response.ok) {
        throw new Error(
          `reading the template failed with ${response.status}: ${await response.text()}`,
        );
      }
      const etag = response.headers.get("etag");
      if (!etag) {
        throw new Error("reading the template returned no etag");
      }
      return { template: await response.json(), etag };
    },

    async put(template, etag, { validateOnly }) {
      const response = await fetch(
        validateOnly ? `${endpoint}?validateOnly=true` : endpoint,
        {
          method: "PUT",
          headers: {
            ...headers,
            "Content-Type": "application/json; UTF-8",
            "If-Match": etag,
          },
          body: JSON.stringify(template),
          signal: AbortSignal.timeout(timeoutMs),
        },
      );
      return { status: response.status, body: await response.text() };
    },
  };
}

/**
 * Rotate the live template and publish it.
 *
 * `remoteConfig.get()` answers `{ template, etag }`; `remoteConfig.put(body,
 * etag, { validateOnly })` answers `{ status, body }`. A template edited between
 * the read and the write is read again, up to `attempts` times.
 */
export async function publishBuild({
  remoteConfig,
  platform,
  condition,
  build,
  dryRun = false,
  attempts = 3,
  log = console.log,
}) {
  for (let attempt = 1; attempt <= attempts; attempt += 1) {
    const { template, etag } = await remoteConfig.get();
    const rotation = rotateBuilds(template, { platform, condition, build });
    if (!rotation.changed) {
      log(
        `${platform}, ${condition}: latest build is already ${rotation.latest}, nothing to publish.`,
      );
      return rotation;
    }
    assertOnlyBuildsChanged(template, rotation.template, {
      platform,
      condition,
    });

    const body = {
      ...rotation.template,
      version: {
        description: `Nightly ${platform} build ${build} for ${condition}`,
      },
    };
    const validation = await remoteConfig.put(body, etag, {
      validateOnly: true,
    });
    if (isVersionConflict(validation)) {
      log(
        `The template changed while validating (attempt ${attempt} of ${attempts}).`,
      );
      continue;
    }
    requireSuccess(validation, "validating the template");
    if (dryRun) {
      log(
        `${platform}, ${condition}: would publish minimum ${rotation.minimum}, latest ${rotation.latest}.`,
      );
      return rotation;
    }

    const publication = await remoteConfig.put(body, etag, {
      validateOnly: false,
    });
    if (isVersionConflict(publication)) {
      log(
        `The template changed while publishing (attempt ${attempt} of ${attempts}).`,
      );
      continue;
    }
    requireSuccess(publication, "publishing the template");
    log(
      `${platform}, ${condition}: published minimum ${rotation.minimum}, latest ${rotation.latest}.`,
    );
    return rotation;
  }
  throw new Error(`the template changed during each of ${attempts} attempts`);
}

function findParameter(template, key) {
  const parameter =
    template.parameters?.[key] ??
    Object.values(template.parameterGroups ?? {}).find(
      (group) => group.parameters?.[key],
    )?.parameters[key];
  if (parameter === undefined) {
    throw new Error(`parameter "${key}" is not defined in the template`);
  }
  return parameter;
}

function storedBuild(parameter, key, condition) {
  const stored = parameter.conditionalValues?.[condition];
  if (stored === undefined) {
    return 0;
  }
  if (!Object.hasOwn(stored, "value")) {
    throw new Error(
      `"${key}" for "${condition}" is not a plain value: ${JSON.stringify(stored)}`,
    );
  }
  return WHOLE_NUMBER.test(stored.value.trim())
    ? Number(stored.value.trim())
    : 0;
}

// The API documents both a 409 and a 400 "version mismatch" for a stale etag.
function isVersionConflict({ status, body }) {
  return status === 409 || (status === 400 && /version mismatch/i.test(body));
}

function requireSuccess({ status, body }, action) {
  if (status < 200 || status >= 300) {
    throw new Error(`${action} failed with ${status}: ${body}`);
  }
}

function withoutVersion({ version: _version, ...template }) {
  return template;
}

function differences(before, after, path = []) {
  if (
    isContainer(before) &&
    isContainer(after) &&
    Array.isArray(before) === Array.isArray(after)
  ) {
    const keys = new Set([...Object.keys(before), ...Object.keys(after)]);
    return [...keys].flatMap((key) =>
      differences(before[key], after[key], [...path, key]),
    );
  }
  return Object.is(before, after) ? [] : [path];
}

function isContainer(value) {
  return typeof value === "object" && value !== null;
}

function startsWith(path, prefix) {
  return prefix.every((segment, index) => path[index] === segment);
}
