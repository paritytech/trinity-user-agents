---
"@parity/truapi": major
"@parity/truapi-host": minor
---

`createTransaction` moves to v0.3 and drops the `contacts` parameter. The host no longer replaces declared contact handles with the accounts they resolve to: it signs the call exactly as given, so a handle left in the call is signed as the 32 bytes it is and pays nobody. v0.1 and v0.2 callers still fill the field, and the host ignores it. The parameter did not keep the recipient private, because the signed transaction carried the resolved account back to the product. A product built against this version needs a host that serves v0.3 of `createTransaction`; an older host refuses it with `UnsupportedVersion`, which products see as `Unsupported`, and earlier ones answer with `MalformedFrame`.

The handle cache and `notifyContactsChanged` / `notify_contacts_changed` are removed from the core, the wasm and UniFFI surfaces, the `@parity/truapi-host` worker protocol, and the Swift and Kotlin host packages. Nothing reads the cache once substitution is gone. `contacts.pick` still mints and returns a handle.