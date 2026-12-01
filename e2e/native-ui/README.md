# Native UI flows

[Maestro](https://maestro.dev) flows that drive the iOS and Android host apps through their own screens. One flow serves both apps: it finds elements by the iOS accessibility identifiers in `hosts/ios/Packages/ExternalAccessibility` and by Android test tags with the same names, which the app exposes as resource ids.

- `smoke.yaml`: starts the signed-in app, finds the account's username on the Pocket tab, opens the cash card's Send screen, confirming a restored balance first when the app asks, and backs out, opens Settings, and returns to Chats.
- `onboarding.yaml`: clears the app and restores the same account from its recovery phrase through the onboarding screens, then finds its username on the Pocket tab. The app finds the username on chain, so the account must already hold one.
- `flows/`: steps the flows share, such as opening a tab. iOS tucks its docklet away after a few idle seconds, so opening a tab there swipes it back in first. The e2e Android build keeps its docklet on screen.
- `run.mjs`: runs `smoke.yaml` and then `onboarding.yaml`, and writes a JUnit report and Maestro's debug output per flow and one `report.md` to `--out`. Maestro logs the commands it runs, so it replaces the recovery phrase in everything it writes.

`.github/workflows/host-playground-e2e.yml` runs them on iOS after host-playground, against the same app and account, so they run whenever that workflow's iOS job does. The username they look for is the one the e2e account holds, set next to that step.

The Android flow does not run in CI yet. The CI emulator renders in software, and its process often exits during the tab switch into or out of Settings, so the flow passes there only some of the time.

## Running locally

Install the Maestro CLI, sign in to the app on a simulator or emulator with the account whose recovery phrase is in the file, then:

```bash
node e2e/native-ui/run.mjs --platform ios --app-id io.parity.polkadotapp \
  --username <the account's username> --mnemonic-file <path> --out target/native-ui [--device <udid>]
```

A nightly build signed in by hand works. Its Android docklet hides itself, so turn off Settings > Auto-hide docklet first. `maestro hierarchy` prints the ids on screen while a flow is being written.
