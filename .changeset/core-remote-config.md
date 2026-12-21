---
"@parity/truapi-host": major
---

The core declares every Remote Config key the core and the apps read as `CoreRemoteConfig`, each named in Remote Config by its variant name in snake case (`materials_enabled`, `app_update_minimum_build_ios`, `funding_config`) and holding a `CoreRemoteConfigValue`: on/off, a whole number or text. A key reads its debug-menu override, else the value Firebase holds, else its fallback: off, 0 or empty text.

Native hosts open a `CoreRemoteConfigStore` at launch with `CoreRemoteConfigStore.open(databaseDirectory, overrides)`, before any runtime exists, and pass it to `TrUAPIHostRuntime` as the new `remoteConfig` argument. The store opens the core database, answers `value(key)` without waiting, takes the strings Remote Config holds through `setRemoteValues` and reads each as its key's type, lists every key for a debug menu through `states()`, and stores overrides of any type in the core database through `setOverride`. A store opened with `CoreRemoteConfigOverrides.Ignored`, for a build without a debug menu, applies no stored override and accepts none.

`HostRuntimeConfig.materialsEnabled` and `HostRuntimeConfig.databaseDirectory` are removed: the `materials_enabled` key decides whether the host draws materials, and the store names the database directory. Other embedders fill a `CoreRemoteConfigTable` and install it with `HostRuntime::set_remote_config` in place of `SigningHostConfig.materials_enabled`.
