---
"@parity/truapi-host": major
---

The core declares every Remote Config key the core and the apps read as `CoreRemoteConfig`, each named in Remote Config by its variant name in snake case (`materials_enabled`, `app_update_minimum_build_ios`, `funding_config`) and holding a `CoreRemoteConfigValue`: on/off, a whole number or text. A key reads its debug-menu override, else the value Firebase holds, else its fallback: off, 0 or empty text.

Native hosts open one `CoreRemoteConfigStore` before runtime startup and pass it to `TrUAPIHostRuntime` as `remoteConfig`. Debug builds pass their host-global storage to `CoreRemoteConfigStore.open` to restore device overrides. Builds without a debug menu pass no backend. Forward activated Firebase values with `setRemoteValues` and read the effective value synchronously with `value`.

On iOS, use `HostCoreStorage` for `HostBridge.coreStorage`. On Android, import `uniffi.truapi.HostCoreStorage` and remove `suspend` from `read`, `write` and `clear`. Product-scoped `HostStorage` remains asynchronous. Implementers of the raw UniFFI `HostCallbacks` interface return the backend from `coreStorage()`.

Use `materials_enabled` in place of `HostRuntimeConfig.materialsEnabled`. Keep passing `HostRuntimeConfig.databaseDirectory` to the runtime. Other embedders fill a `CoreRemoteConfigTable` and install it with `HostRuntime::set_remote_config` in place of `SigningHostConfig.materials_enabled`.
