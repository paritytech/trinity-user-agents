# App update prompt

The iOS and Android apps ask testers to install a newer nightly, and stop them using a build that is too far behind. Two Remote Config values per platform drive the prompt, and the nightly workflows set them after each build. The pattern follows Firebase's [minimum version guide](https://firebase.google.com/docs/remote-config/use-cases/minimum-version), comparing build numbers instead of version names.

## Values

| Parameter | Type | What the app does |
| --- | --- | --- |
| `app_update_minimum_build_<platform>` | Number | A build below it shows a full-screen "Update required" that cannot be dismissed. |
| `app_update_latest_build_<platform>` | Number | A build below it, but not below the minimum, shows "Update available" with "Update" and "Later". "Later" hides it until the app is next launched. |
| `app_update_url_<platform>` | String | Where "Update" goes: the TestFlight public link on iOS, the App Distribution tester page on Android. Without it the prompt shows no button. |

`<platform>` is `android` or `ios`, and each app reads only its own three keys. Build numbers and tester links differ per platform, and the project's conditions tell nightly builds from store builds, not iOS from Android, so the key names are what keeps the platforms apart.

The build is `versionCode` on Android and `CFBundleVersion` on iOS. A missing value, a value that is not a whole number, or a fetch that fails counts as no threshold, so the app never blocks by mistake. The default values stay `0` and the values are set only under the condition that matches the builds meant to prompt, so any other build, such as a debug build or a store build, never prompts.

## How a nightly sets them

Once testers can install a nightly, the `update-prompt` job of `android-nightly.yml` (after the App Distribution upload) or `ios-nightly.yml` (after TestFlight has processed the build and handed it to its group) runs `scripts/publish-app-update-values.mjs` for its platform and that platform's condition with the new build number:

- A build that is not above the current latest changes nothing, so a rerun or a late build never lowers a value.
- Otherwise the minimum becomes the larger of the current minimum and the current latest, and the latest becomes the new build.

A tester one nightly behind is asked to update, and two nightlies behind is blocked. A block only ever starts once a newer build that lifts it has been installable for a night.

The Remote Config API only publishes whole templates, and this template also carries every other setting the apps read. The script reads the live template, changes the platform's two values for the condition, and refuses to publish if anything else differs. It validates the result, then publishes against the etag it read, and reads again if someone edited the template in the meantime. Each publish is described as `Nightly <platform> build <n> for <condition>` in the console's version history.

## Changing the values by hand

- To force a fix out, raise the platform's `app_update_minimum_build_<platform>` for the condition to that build in the Firebase console. A nightly never lowers a minimum set by hand.
- To unblock testers after a bad build, lower the platform's values for the condition in the console. The next nightly rotates from the values it finds.
- To stop publishing for a platform, clear its condition variable in the repository settings.

## One-time setup

1. In each Firebase project, for each platform it serves, create `app_update_minimum_build_<platform>` and `app_update_latest_build_<platform>` as Number parameters with default `0`, and `app_update_url_<platform>` as a String parameter with an empty default. Use the project's existing condition that matches nightly builds only, the one on the `environment` custom signal being `nightly`, which both apps send, and give `app_update_url_<platform>` its value under it. No platform condition is needed. Values under the condition that matches store builds make those builds prompt too.
2. In Google Cloud, create a service account that holds only Firebase Remote Config Admin (`roles/cloudconfig.admin`) on each project. Grant Workload Identity User (`roles/iam.workloadIdentityUser`) on it to the GitHub pool named by the `GCP_WORKLOAD_IDENTITY_PROVIDER` secret, limited to `android-nightly.yml` and `ios-nightly.yml` on `main` in a run started by a schedule or by hand. The grant names the workflow file and the event, so an `update-prompt` job moved to another file, or started by another event, gets no credential until the grant names that too. Enable the Firebase Remote Config API.
3. In the repository settings, add the secrets `APP_UPDATE_SERVICE_ACCOUNT` (the account's email), `ANDROID_FIREBASE_PROJECT_ID` and `IOS_FIREBASE_PROJECT_ID`, and the variables `ANDROID_NIGHTLY_UPDATE_CONDITION` and `IOS_NIGHTLY_UPDATE_CONDITION` (the name of the nightly condition in each platform's project). Until a platform has all three, its job logs a notice and publishes nothing.

To rehearse against the live template without publishing, `--dry-run` only asks the API to validate the result:

```bash
REMOTE_CONFIG_PROJECT_ID=<project> \
REMOTE_CONFIG_ACCESS_TOKEN="$(gcloud auth print-access-token --impersonate-service-account=<account> --scopes=https://www.googleapis.com/auth/firebase.remoteconfig)" \
APP_UPDATE_PLATFORM=<android|ios> APP_UPDATE_CONDITION='<condition>' BUILD_NUMBER=<build> \
node scripts/publish-app-update-values.mjs --dry-run
```
