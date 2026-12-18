---
"@parity/truapi": major
"@parity/truapi-host": minor
---

`permissions.requestDevicePermission` version 2 answers `"Granted"`, `"NotGranted"` or `"Restricted"`, so a product tells a capability the system blocks, such as a camera under Screen Time, from one the user refused. Compare the answer to `"Granted"` where version 1 read `.granted`. A version 1 caller still gets `granted`, which is `false` for a system block. A product built against this version needs a host that serves version 2 of `permissions.requestDevicePermission`. Hosts from 0.27 refuse it with `UnsupportedVersion`, which products see as `Unsupported`, and earlier ones answer with `MalformedFrame`. The iOS app reports `"Restricted"` for the camera and the microphone. A web host reports it by answering `Restricted` from `permissionStatus.devicePermissionStatus`.
