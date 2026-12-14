# Device authentication and confirmation gates

Device authentication asks the person holding the phone for biometrics or the device screen lock (PIN, pattern or password). The app uses it before any CASH spend at or above the payment threshold, matching iOS. Revealing the recovery phrase keeps its own gate.

Why: an unlocked phone must not be enough to make a large payment.

The gate sits before the spend, not at key access. Keys stay readable without device authentication.

## Rules at a glance

1. **`major`** — Any CASH spend, with or without a confirm control, calls `PaymentAuthenticationUseCase.authenticateIfRequired(amount)` before its action runs, and runs the action only on success. Only amounts at or above the payment threshold prompt.
2. **`major`** — Gates use `performOneTimeAuthentication()`, never `performSessionAuthentication()`. A past authentication never counts toward a later gate.
3. **`major`** — Signing, pairing, cross-product proofs and backups do not prompt. Adding a gate to a non-payment control needs a matching iOS decision first.

## Confirmation gates

### Rule

For a transfer, on a tap of the confirm control, the app shows the device authentication prompt before the action runs. On success the action runs as before. On a cancel or a failure nothing runs and the screen stays in its pre-tap state. A cancel shows nothing. A failure, such as no screen lock, missing hardware or a prompt error other than a cancel, shows `AuthenticationFailedPresentationError`.

Each gated action prompts every time it meets its condition in the table below. A request made while a prompt is live fails at once and runs nothing.

With no screen lock set, the existing helper opens the system enrolment settings. The action runs only if the device is secure afterwards and the prompt then succeeds. Otherwise the gate fails.

### Gated actions

| Action | Gate location |
|--------|---------------|
| Transfer submit at or above the payment threshold, after validation and any privacy confirmation | `SendEnterAmountViewModel.onConfirmClick` |
| Product `payment.request` at or above the payment threshold, whitelisted products included | `RealRequestPaymentUseCase.authorize` |

A payment request runs: the Confirm sheet (skipped for a whitelisted product), then the gate, then the privacy warning when one is needed. A cancel or a failure of the gate rejects the payment: the product gets `PaymentRequestError.Rejected` and the app shows no error, the same as iOS. A sheet that cannot be shown, for example because the activity already saved its state, rejects the payment the same way (`ProductsRouter.openPaymentRequestPrompt` returns false).

### Payment threshold

A transfer or a product payment request prompts only when its amount is at least half of `CoinageBalance.total` or 50 CASH, whichever is lower. A smaller amount runs without a prompt. If the balance cannot be read, the gate prompts. The rule is `RealPaymentAuthenticationUseCase` in `feature/coinage/impl`.

### Where the gate goes

A transfer's confirm handler calls the gate through its interactor (`SendEnterAmountInteractor.authenticateIfRequired`) and wraps its existing body in `BaseViewModel.onAuthenticated`, which runs it on success and shows `AuthenticationFailedPresentationError` on failure. A product payment request calls `PaymentAuthenticationUseCase` from `RealRequestPaymentUseCase`, outside any prompt ViewModel, so a whitelisted product that sees no sheet still goes through it. The recovery phrase reveal (`BackupStatusViewModel.onShowMnemonic`) uses `BackupStatusInteractor.performOneTimeAuthentication` with the same `onAuthenticated` handling.

A cancel arrives as `AuthenticationCancelledException`, a `UserCancellation`, which `showPresentationError` drops. The prompt errors that count as a cancel are `ERROR_USER_CANCELED`, `ERROR_NEGATIVE_BUTTON` and `ERROR_CANCELED` (`biometricPromptError`). Any other prompt error arrives as `AuthenticationFailedException`, which it shows. A product payment request shows neither: every non-success becomes `PaymentRequestError.Rejected`.

### Helper behaviour

The helper is `RealBiometricsService.performOneTimeAuthentication` in `tools/biometrics/impl`.

- A request while a prompt is live fails at once with `AuthenticationCancelledException`.
- `BiometricPromptAuthenticationMethod` never throws. With no activity attached it returns `AuthenticationFailedException`. A transfer always has one, since it starts from a tap; a whitelisted product's payment request has no tap and can hit this, which rejects the payment. Any other exception from the prompt or the enrolment launch, such as `ActivityNotFoundException` on a device with no enrolment screen, becomes a failure too, so the gate shows it.
- If the system cancels a live prompt, for example when the app leaves the foreground, the prompt reports an error, which maps to a cancel. A transfer screen stays in its pre-tap state; a payment request is rejected.
- A request made after the activity saved its state, for example when validation finishes after the app left the foreground, fails at once as a cancel. `BiometricPrompt` would otherwise drop it without a callback.
