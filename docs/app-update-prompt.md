# App update prompt

The iOS and Android apps ask testers to install a newer nightly, and can stop them using a build that is too far behind. Two Remote Config values per platform drive the prompt: the nightly workflows set the latest build after each nightly, and the minimum is set by hand. The pattern follows Firebase's [minimum version guide](https://firebase.google.com/docs/remote-config/use-cases/minimum-version), comparing build numbers instead of version names.

## Values

| Parameter | Type | What the app does |
| --- | --- | --- |
| `app_update_minimum_build_<platform>` | Number | A build below it shows a full-screen "Update required" that cannot be dismissed. |
| `app_update_latest_build_<platform>` | Number | A build below it, but not below the minimum, shows "Update available" with "Update" and "Later". "Later" hides it until the app is next launched. |
| `app_update_url_<platform>` | String | Where "Update" goes: the TestFlight public link on iOS, the App Distribution tester page on Android. Without it the prompt shows no button. |

`<platform>` is `android` or `ios`, and each app reads only its own three keys. Build numbers and tester links differ per platform, and the project's conditions tell nightly builds from store builds, not iOS from Android, so the key names are what keeps the platforms apart.

The build is `versionCode` on Android and `CFBundleVersion` on iOS. A missing value, a value that is not a whole number, or a fetch that fails counts as no threshold, so the app never blocks by mistake. The default values stay `0` and the values are set only under the condition that matches the builds meant to prompt, so any other build, such as a debug build or a store build, never prompts. On iOS, builds compiled with `DEBUG` or `E2E_TEST` leave the prompt out, because their build number is the project's rather than a nightly's. `DEBUG` covers the Debug and DevCI configurations. `E2E_TEST` covers the `build_app_simulator` lane, which builds the Nightly configuration for UI automation and so matches the nightly condition. To see the prompt while working on it, build the Nightly configuration in Xcode.

On Android, the nightly that the host-playground e2e builds with its hooks (`e2e/host-playground/android`) is built without `CI_BUILD_ID`, so its `versionCode` is the default rather than a nightly's. Its hooks call `AppUpdatePromptService.disable()` at launch, so that build shows neither prompt.

## How a nightly sets them

Once testers can install a nightly, the `update-prompt` job of `android-nightly.yml` (after the App Distribution upload) or `ios-nightly.yml` (after TestFlight has processed the build and handed it to its group) runs `scripts/publish-app-update-values.mjs` for its platform and that platform's condition with the new build number. The new build becomes the latest, unless the current latest is already at or above it, so a rerun or a late build never lowers it.

Every tester on an older build is then asked to update. A nightly never changes the minimum, so it never blocks anyone.

Only a build of `main` publishes. An iOS night started with another `source_ref` builds that branch and leaves the values alone.

The Remote Config API only publishes whole templates, and this template also carries every other setting the apps read. The script reads the live template, changes the platform's latest build for the condition, and refuses to publish if anything else differs. It validates the result, then publishes against the etag it read, and reads again if someone edited the template in the meantime. Each publish is described as `Nightly <platform> build <n> for <condition>` in the console's version history.

## Changing the values by hand

- To force a fix out, or to stop testers using builds that no longer work, raise the platform's `app_update_minimum_build_<platform>` for the condition to the first build they need. Testers below it are blocked until they update.
- To unblock testers after a bad build, lower the platform's values for the condition in the console. The next nightly raises the latest from the value it finds.
- To stop publishing for a platform, clear its condition variable in the repository settings.

## One-time setup

The devops team manages the service account the jobs publish with. It holds only Firebase Remote Config Admin (`roles/cloudconfig.admin`) on the project, and its Workload Identity grant trusts only `android-nightly.yml` and `ios-nightly.yml` on `main`, in a run started by a schedule or by hand. The grant binds on `job_workflow_ref`, the file that holds the job, because the iOS run starts in `ios-nightly-prepare.yml`, which its token names as `workflow_ref`. Ask them to change the grant before moving an `update-prompt` job to another file or starting it from another event, or the job gets no credential.

To turn publishing on for a platform:

1. Create `app_update_latest_build_<platform>` as a Number parameter with the default value `0`. The script refuses to run when it is missing. Create `app_update_minimum_build_<platform>` the same way when you first need to block a build.
2. Give `app_update_url_<platform>` its value under the condition that matches nightly builds only, the one on the `environment` custom signal being `nightly`. Without it the prompt shows no button.
3. Add the repository secrets `APP_UPDATE_SERVICE_ACCOUNT` (the account's email), `ANDROID_FIREBASE_PROJECT_ID` and `IOS_FIREBASE_PROJECT_ID`.
4. Add the platform's variable, `ANDROID_NIGHTLY_UPDATE_CONDITION` or `IOS_NIGHTLY_UPDATE_CONDITION`, set to that condition's name. Until a platform has the secrets and its variable, its job logs a notice and publishes nothing.
