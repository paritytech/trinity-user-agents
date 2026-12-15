---
"@parity/truapi-host": major
---

A host build can add to the core's reserved values, in the `reservedValues` of its build config. The test host's
`testStack.reservedValues` replaces `testStack.allowsReservedValues` and takes a `ReservedValuesPolicy`, whose doc says
what the core reserves and which policies it refuses. The core refuses a field `testStack` does not have, so a config
that still passes `allowsReservedValues` is refused by name. The bundled descriptor has to pass the build's policy even
on a device that holds a newer stored copy, so a build whose policy refuses its own bundle fails to start everywhere.
