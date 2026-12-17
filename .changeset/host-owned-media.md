---
"@parity/truapi": minor
"@parity/truapi-host": major
---

The `Media` service lets a product hold audio, video and screen-sharing calls that the host runs. The product gets session handles, call state and picture rectangles, and never media streams, SDP, ICE or peer addresses. It uses wire trait 218, a prototype number that can change while the realtime media RFC is under review. A host that passes no media backend answers `Unsupported`. `@parity/truapi-host/web` exports `createBrowserMediaBackend` for browser hosts. A request takes a `timeoutMs` option, because setting up a call can wait on the wallet for longer than the default.

Every web and Node host supplies two more `CoreStorage` callbacks, whether or not it runs calls. `compareExchangeCoreStorage(key, expected, replacement, notifyOnSuccess)` writes `replacement` only if the slot holds exactly `expected`, as one step for every core that shares the store, and answers whether it did. With `notifyOnSuccess`, the host then calls `coreStorageChanged(key)` itself. `coreStorageChanged(key)` reports that a stored user decision changed, and the host calls `refreshPermissionAuthorization` on every core that shares the store. The native storage protocols of `@parity/ios-host` and `@parity/android-host` require a `storageIdentifier`, which is the same for all the objects that open one store.
