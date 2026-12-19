---
"@parity/truapi-host": major
---

The core declares the feature flags of the core and the apps as `CoreFlag`, each under a Remote Config key that is its variant name in snake case (`materials_enabled`, `quickjs_enabled`, `collectibles_enabled`). A flag reads on when a debug-menu override says so, else when Firebase says so, else off.

Native hosts open a `CoreFlagStore` at launch with `CoreFlagStore.open(databaseDirectory, overrides)`, before any runtime exists, and pass it to `TrUAPIHostRuntime` as the new `flags` argument. The store opens the core database, answers `flag(flag)` without waiting, takes Remote Config's on/off values through `setRemoteFlags`, lists every flag for a debug menu through `flags()`, and stores overrides in the core database through `setFlagOverride`. A store opened with `FlagOverrides.Ignored`, for a build without a debug menu, applies no stored override and accepts none.

`HostRuntimeConfig.materialsEnabled` and `HostRuntimeConfig.databaseDirectory` are removed: the `materials_enabled` flag decides whether the host draws materials, and the store names the database directory. Other embedders fill a `CoreFlags` table and install it with `HostRuntime::set_flags` in place of `SigningHostConfig.materials_enabled`.
