---
title: "Host-owned WebRTC for products"
owner: "@BigTava"
status: draft
---

# RFC — Host-owned WebRTC for products

## Summary

A `Media` service lets a product place and answer audio, video and screen-sharing calls that the host runs. The host
owns the WebRTC connections, the signalling, the camera and microphone, and the pictures on screen. The product says who
to call and where each picture goes, and it is told how the call is going.

## Motivation

A product that wants a call has to run WebRTC in its own web view. Jollity does this today with 43 source files, which
cover signalling, relay credentials, reconnection and network checks. The next product that needs a call has to build
the same again.

A product that runs WebRTC also receives the camera and microphone streams and the IP address of every person in the
call. The user has no single place to see that a call is running, or to end it.

## Requirements

- **One implementation**: a product makes a call without shipping WebRTC code.
- **Consent**: no call starts, and nothing is captured, before the user allows it.
- **Control**: the user can always see that a call is running and end it from the host.
- **Group size**: a host carries at least six people in a call, counting the user.
- **All or nothing**: a host that cannot provide the whole service answers `Unsupported`.

## Approach

The design has five parts:

- a session that the product creates and the host runs,
- signalling between hosts over the Statement Store,
- pictures that the host draws,
- a calling permission,
- a connection policy that belongs to the host.

The browser, iOS and Android hosts have a prototype in
[#2245](https://github.com/paritytech/trinity-user-agents/pull/2245).

### Sessions

A session is one call. The product creates it, adds people to it and ends it. The host gives the product a handle for
the session and one for each remote person.

What a product can do with the `Media` service:

| Action             | Effect                                                                     |
| ------------------ | -------------------------------------------------------------------------- |
| Create a session   | Asks for consent and starts the chosen local tracks. Connects to nobody.   |
| Add a person       | Invites one account of the same product. The invitation lasts 60 seconds.  |
| Answer or refuse   | Decides an incoming invitation once.                                       |
| Set local tracks   | Turns the microphone, the camera or screen sharing on or off.              |
| Set pictures       | Replaces the whole layout of pictures in one step.                         |
| Remove or end      | Drops one person, or ends the call for the user.                           |
| Subscribe          | Streams the state of every session, starting with a full snapshot.         |

Each request that starts something carries an id that the product picks. If the reply is lost, the product uses that id
to read the outcome or to cancel.

The product sees whether each person is connecting, connected or gone, and whether each track is live. It gets the kind
of camera and audio output in use, such as front camera or headset, and never a device name.

### Signalling

A product names the account it wants to call. The two hosts exchange the connection details in sealed messages over the
Statement Store. The product does not see or carry them, so it never receives a session description or a candidate
through the service.

A running call keeps its audio and video while the Statement Store is unreachable. New calls wait until it is back.

An incoming call reaches a product that is already running. Waking a product for a call is out of scope.

### Pictures

The product sends a rectangle for each picture, with a corner radius and a choice of above or below its own content. The
host draws the camera or the shared screen there. The product cannot read the pixels, and the picture takes no touches.

The product cannot rotate a picture or place it between two of its own elements.

### Permission model

Calling is a new remote permission, `Calling`. It covers one product, one account and one network. Products that a host
trusts by default are asked for it too.

The microphone and the camera also need their own device permissions. Screen sharing goes through the picker of the host
or the system, so the product never names a window.

A call that the user does not allow fails with a denied error. Withdrawing the calling, microphone or camera permission
ends the calls that depend on it. The host shows that a call is running, and the product cannot hide that.

### Connection policy

The host chooses the path and holds the relay credentials. It tries a direct connection first and falls back to a TURN
relay. On a direct connection each person in the call can learn the IP address of the others from network traffic, even
though the product does not receive it.

## Trade-offs

- **More work in each host.** The [API guidelines](../guides/api-design.md) ask for a small host part. Capture,
  connections and drawing need one implementation per host.
- **Less freedom for the product.** Effects on the video, recording and a choice of codec are not possible.
- **No path to other apps.** Both ends need a host with this service.
- **Group size is limited.** Each person sends to every other person. Larger calls need a media server.

The alternatives considered:

- **The product keeps WebRTC and sees the IP addresses.** It is the least work and keeps every feature of Jollity. Each
  product still ships its own WebRTC.
- **The product keeps WebRTC and the host forces a relay.** Only the relay sees the IP addresses, which also hides them
  from the other people in the call. Every stream then costs relay traffic, and each product still ships its own WebRTC.
- **Another protocol instead of WebRTC.** QUIC also needs an IP address, and it would leave capture timing, echo
  cancellation and congestion control for audio and video to be built.

## Open questions

1. **Is hiding the IP address from the product a hard requirement?** The host can own the calls without it. If it is not
   required, the product could receive the video stream and draw it, which keeps effects and layout in the product.
   Where the product still runs its own WebRTC next to the service, the address is not hidden either.
2. **Should people in a call be able to hide their IP address from each other?** Only a relay or a media server does
   that. The proposed default is direct first, with a policy of relay only that a host can set.
3. **Does a session carry small messages?** Jollity sends gestures and clock checks over its WebRTC connection. Without
   messages in the service it has to keep its own connection or send them another way. The proposed answer is yes, with
   a limit on size and rate.
4. **Which account does a call use?** The prototype always uses the first account of a product, and Jollity plays with
   its second. The proposed answer is that the product picks one of its own accounts.
