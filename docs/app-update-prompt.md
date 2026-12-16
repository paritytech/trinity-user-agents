# App update prompt

The iOS and Android apps ask testers to install a newer nightly, and stop them using a build that is too far behind. Two Remote Config values per Firebase app drive the prompt, and the nightly workflows set them after each build. The pattern follows Firebase's [minimum version guide](https://firebase.google.com/docs/remote-config/use-cases/minimum-version), comparing build numbers instead of version names.

## Values

| Parameter | Type | What the app does |
| --- | --- | --- |
| `app_update_minimum_build` | Number | A build below it shows a full-screen "Update required" that cannot be dismissed. |
| `app_update_latest_build` | Number | A build below it, but not below the minimum, shows "Update available" with "Update" and "Later". "Later" hides it until the app is next launched. |
| `app_update_url` | String | Where "Update" goes: the TestFlight public link on iOS, the App Distribution tester page on Android. Without it the prompt shows no button. |

The build is `versionCode` on Android and `CFBundleVersion` on iOS. A missing value, a value that is not a whole number, or a fetch that fails counts as no threshold, so the app never blocks by mistake. The default values stay `0` and each app gets its own values through an "App" condition, so an app without one, such as a debug build or the App Store app, never prompts.

## How a nightly sets them

Once testers can install a nightly, the `update-prompt` job of `android-nightly.yml` (after the App Distribution upload) or `ios-nightly.yml` (after TestFlight has processed the build and handed it to its group) runs `scripts/publish-app-update-values.mjs` for that app's condition with the new build number:

- A build that is not above the current latest changes nothing, so a rerun or a late build never lowers a value.
- Otherwise the minimum becomes the larger of the current minimum and the current latest, and the latest becomes the new build.

A tester one nightly behind is asked to update, and two nightlies behind is blocked. A block only ever starts once a newer build that lifts it has been installable for a night.

The Remote Config API only publishes whole templates, and this template also carries production settings. The script reads the live template, changes the condition's two values, and refuses to publish if anything else differs. It validates the result, then publishes against the etag it read, and reads again if someone edited the template in the meantime. Each publish is described as `Nightly build <n> for <condition>` in the console's version history.

## Changing the values by hand

- To force a fix out, raise `app_update_minimum_build` for the condition to that build in the Firebase console. A nightly never lowers a minimum set by hand.
- To unblock testers after a bad build, lower the condition's values in the console. The next nightly rotates from the values it finds.
- To stop publishing for a platform, clear its condition variable in the repository settings.

## One-time setup

1. In each Firebase project, create `app_update_minimum_build` and `app_update_latest_build` as Number parameters with default `0`, and `app_update_url` as a String parameter with an empty default. Add a condition that matches nightly builds only, and give `app_update_url` its value under that condition. On Android the nightly is an app of its own, so an "App" condition is enough. The iOS nightly is the App Store app's bundle with the production Firebase app, so its condition must also require the `environment` custom signal to be `nightly`, which only nightly builds set. An "App" condition alone would block App Store users.
2. In Google Cloud, create a service account that holds only Firebase Remote Config Admin (`roles/firebase.remoteConfigAdmin`) on each project. Grant Workload Identity User (`roles/iam.workloadIdentityUser`) on it to the GitHub pool named by the `GCP_WORKLOAD_IDENTITY_PROVIDER` secret, limited to this repository on `main`. Enable the Firebase Remote Config API.
3. In the repository settings, add the secrets `APP_UPDATE_SERVICE_ACCOUNT` (the account's email), `ANDROID_FIREBASE_PROJECT_ID` and `IOS_FIREBASE_PROJECT_ID`, and the variables `ANDROID_NIGHTLY_UPDATE_CONDITION` and `IOS_NIGHTLY_UPDATE_CONDITION` (the condition names). Until a platform has all three, its job logs a notice and publishes nothing.

To rehearse against the live template without publishing, `--dry-run` only asks the API to validate the result:

```bash
REMOTE_CONFIG_PROJECT_ID=<project> \
REMOTE_CONFIG_ACCESS_TOKEN="$(gcloud auth print-access-token --impersonate-service-account=<account> --scopes=https://www.googleapis.com/auth/firebase.remoteconfig)" \
APP_UPDATE_CONDITION='<condition>' BUILD_NUMBER=<build> \
node scripts/publish-app-update-values.mjs --dry-run
```
