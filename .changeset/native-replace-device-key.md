---
"@parity/truapi-host": patch
---

Native hosts can replace the device encryption key while they run, with `replace_device_encryption_key`. A device that takes over another device's key in a device transfer then reads what contacts encrypt to that key. An active session announces `AuthState::Connected` again with the new public key.
