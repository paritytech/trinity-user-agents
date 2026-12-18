---
"@parity/truapi-host": patch
"@parity/truapi": patch
---

dotNS lookups read the network TLD only from the `tld()` function of the dotNS protocol registry. On a registry without
that function, a lookup that needs the TLD no longer tries the `.dot` fallback: it fails with a `ProtocolRegistry.tld()`
error that includes the revert's detail. The registries of all bundled stacks have the function. A lookup also fails
when `tld()` returns a TLD that is not a dot followed by a DNS label (lowercase letters, digits and hyphens), such as
the empty TLD of a registry that never set one.
