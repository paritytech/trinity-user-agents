---
"@parity/truapi-host": major
---

Native hosts tell the core whether this phone is the user's active installation. `HostRuntimeConfig.installationStatus` is required: pass the status the app last saved, or `Unknown`. Report each change with `notifyInstallationStatusChanged`. A host that has no device transfer passes `Active`.

Product calls to NFT purses wait until this phone is the active one and NFT recovery has finished, and answer `Denied` when the user signs out meanwhile. Recovery runs only on the active phone. A phone that becomes active again scans the user's other installations again.

`exportDeviceTransferData` returns the NFT purses of a phone that is handing over: names and owners, the highest key index per purse and installation, handoff marks and cheques. `applyDeviceTransferData` stores them on the phone that replaces it. `nftMovesInFlight` counts the moves a transfer leaves behind.

Rust hosts implement `InstallationProvider` in place of `InstallationIdProvider`, with `current_status` and `active_installation_status` added, and await `start_core_services`.
