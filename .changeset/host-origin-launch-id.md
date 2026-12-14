---
"@parity/truapi": minor
"@parity/truapi-host": minor
---

`HOST_ORIGIN` names which run of the app a signal came from. A host that holds a launch id sends it as `host.launch_id`, so a marker a host raises can be read beside the other signals from that run rather than on its own.

The two hosts hold different sets. `host.app_flavor` is one Android holds and iOS has none of, and `host.launch_id` is one iOS holds and Android has none of, so each sends what it has and a field without an equivalent is absent rather than empty.
