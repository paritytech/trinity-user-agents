---
"@parity/truapi-host": major
---

Hosts implement `settingsStorage` and `secretStorage` in place of `coreStorage`. Keep existing SCALE slot identifiers.
Route session and pairing keys, allowance and AutoSigning keys, pending rotations, the device identity and NFT secrets
through the secret callbacks. Encrypt secret values at rest, exclude them from backups and report inaccessible values
as errors. A pairing host must keep its session store shared across tabs and notify the runtime of changes.

Native bridges provide `HostSettingsStorage` and implement `readSecret`, `writeSecret` and `clearSecret`. The iOS app
moves the device key from UserDefaults to Keychain on startup and verifies the copy before deleting the original.
The Android app keeps its encrypted preference names and format.
