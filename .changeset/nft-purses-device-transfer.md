---
"@parity/truapi-host": major
---

Native hosts tell the core whether this phone is the user's active installation. `HostRuntimeConfig.installationStatus` is required: pass the status the app last saved, or `Unknown`. Report each change with `notifyInstallationStatusChanged`. A host that has no device transfer passes `Active`.

Product calls to NFT purses wait until this phone is the active one and NFT recovery has finished. If the user signs out during the wait, the call returns `Denied`. Recovery runs only on the active phone. A phone that becomes active again scans the user's other installations again.

`exportDeviceTransferData` returns the NFT purse data of a phone that is handing over. The data has each purse with its name, owner and highest item index per installation, the items handed off, and the cheques. `applyDeviceTransferData` stores the data on the new phone. `nftMovesInFlight` counts the moves that a transfer does not carry.

Rust hosts implement `InstallationProvider` in place of `InstallationIdProvider`. It adds `current_status` and `active_installation_status`. `start_core_services` is now async, so hosts must await it.
