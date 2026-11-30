---
"@parity/truapi": patch
---

The `truapi-host signing-host` shell has a `/profile remove` command. It removes the active identity's avatar by writing
the `profile` record without its avatar entries, including one in a format the CLI does not understand, and keeps every
other entry.
