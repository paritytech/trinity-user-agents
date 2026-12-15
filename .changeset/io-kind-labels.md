---
"@parity/truapi": patch
---

An io error's kind goes out as a label rather than as text. The kind is a closed set, so each one is named in the core's own source and the value a marker carries is written there rather than taken from the error. A kind the standard library adds later arrives as `unnamed`, which stays apart from the `Other` the standard library itself defines, so the two are distinguishable in a query.

The names are snake case, as every other label in the table is, so a socket reset reads as `connection_reset` rather than `ConnectionReset`.

Of the keys a marker the core raises declares, one is text, a chain identifier the core derived. Everything else such a marker carries is a count, a flag, or a label from a fixed set.
