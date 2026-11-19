---
"@parity/truapi-provider": minor
---

The browser light client dials WebRTC peers through a dialer the host hands to `setWebRtcDialer`. The provider opens no WebRTC connection itself. It asks the dialer to dial, open and close data channels and send bytes, and the dialer reports back through `WebRtcConnectionEvents`. Without a dialer no WebRTC peer is dialed.
