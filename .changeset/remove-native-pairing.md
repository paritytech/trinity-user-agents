---
"@parity/truapi-host": major
---

The native runtime no longer answers pairing itself. `TrUAPIHostRuntime` on iOS and Android has no `notifyPairingAllowanceAllocation`, `notifyPairingFailed`, `establishPairing`, `resumePairing` or `disconnectPairedHost`, the bindings have no `parsePairingDeeplink`, `NativeAnnouncedPairing`, `NativePairingError`, `PairedSsoPeer` or `ResponderExit`, and `HostBridge` has no `devicePaired` callback. A native wallet runs its own pairing transport and binds each paired host with `openSsoService(ownStatementAccountId, ownEncryptionPublicKey, pairedHost)`, handing the core every decrypted message from it.
