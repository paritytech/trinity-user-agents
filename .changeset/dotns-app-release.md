---
"@parity/truapi-host": minor
---

Add `lookupDotnsAppRelease` for versioned and unversioned DotNS app releases. Supply a view callback bound to a verified chain and block. The lookup distinguishes missing records from failed reads and does not select another chain or fetch the archive.
