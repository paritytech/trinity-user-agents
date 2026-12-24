# Native UI flows

[Maestro](https://maestro.dev) flows that drive the iOS and Android host apps through their own screens. One flow serves both apps: it finds elements by the iOS accessibility identifiers in `hosts/ios/Packages/ExternalAccessibility` and by Android test tags with the same names, which the app exposes as resource ids.

- `smoke.yaml`: starts the signed-in app, finds the account's username on the Pocket tab, opens the cash card's Send screen, confirming a restored balance first when the app asks, and backs out, opens Settings, and returns to Chats.
- `chat/`: a chat and a payment between the account and a peer account on a second device. The account invites the peer, the peer accepts and replies, the account sends it a cent from the chat, and the peer sees it reach its balance. Chats live only on the device, so every run starts them again from a fresh restore, and the peer opens the invitation that carries this run's message. Nothing tops the account up, and a cent a run lasts its balance a long time.
- `onboarding.yaml`: clears the app and restores the same account from its recovery phrase through the onboarding screens, then finds its username on the Pocket tab. The app finds the username on chain, so the account must already hold one.
- `flows/`: steps the flows share, such as starting the app or opening a tab. iOS tucks its docklet away after a few idle seconds, so opening a tab there swipes it back in first. The e2e Android build keeps its docklet on screen and shows no update prompt.
- `run.mjs`: runs `smoke.yaml`, then, given a peer, restores the peer on its own device and runs the `chat/` steps in order, stopping at the first that fails, and then `onboarding.yaml`. On iOS it creates the peer's simulator from the account's own, with the same app, and deletes it at the end. On both iOS simulators it marks the keyboard's swipe typing introduction as seen, since a fresh simulator shows it over the screen the first time a keyboard opens. It writes a JUnit report and Maestro's debug output per flow and one `report.md` to `--out`. On Android it also streams the device log to `logcat.txt` and saves the device's memory and frame stats after a failing flow. Maestro and logcat write to a temporary folder, and only their text output, with every line that could hold the recovery phrase removed, and the screenshots of the flows that never show a recovery phrase reach `--out`.

`.github/workflows/host-playground-e2e.yml` runs them on both platforms after host-playground, against the same app and account, so they run whenever that workflow does. The username they look for is the one each e2e account holds, set next to the step. On iOS the peer is the account `E2E_IOS_PEER_MNEMONIC` holds. The Android emulator there renders with Lavapipe (`-gpu lavapipe`), since its SwiftShader renderer crashes the emulator during the flows.

## Running locally

Install the Maestro CLI and an e2e build of the app, the one `host-playground-e2e.yml` builds, on a simulator or emulator, sign in with the account whose recovery phrase is in the file, then:

```bash
node e2e/native-ui/run.mjs --platform ios --app-id io.parity.polkadotapp \
  --username <the account's username> --mnemonic-file <path> --out target/native-ui [--device <udid>] \
  [--peer-username <the peer's username> --peer-mnemonic-file <path>]
```

The onboarding flow clears the app, so it ends signed in again but with everything else on the device reset. The e2e builds skip Face ID and the update prompt, and keep the Android docklet on screen. Every restore of the shared account finds an earlier run's active installation, so the iOS e2e build activates itself from the Device Transfer screen the way a person without the old phone would. A nightly build also gets through the flows on iOS when Face ID is enrolled in the simulator and matched while it asks, but on Android its docklet hides itself after the reset. `maestro hierarchy` prints the ids on screen while a flow is being written.
