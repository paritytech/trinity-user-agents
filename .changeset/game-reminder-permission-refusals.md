---
"@parity/truapi": major
"@parity/truapi-host": major
---

`game.remindNextGame` version 2 answers with the `alarm`, `notifications` and `calendar` permissions the host consulted, each `Granted`, `Refused` or `NotAsked`, and a version 1 caller still gets an empty success. `GameHostBridge.scheduleReminder` returns that `HostRemindNextGameResponse` on iOS and Android, and `GamePlatform.scheduleGameReminder` in `@parity/truapi-host` resolves it. A host fails the call as a host failure, and drops the reminder the product held, when the OS refuses the calendar or the permission that delivers the reminder.
