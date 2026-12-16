---
title: "Product health check"
owner: "@filvecchiato"
status: draft
---

# RFC — Product health check

## Summary

A probe is one host-initiated TrUAPI call that the product's SDK answers with no product code. The host probes every
product execution when the application becomes active. It reloads an execution whose connection is gone, and offers
the user a reload for one that is connected and does not answer before the deadline.

## Motivation

A product runs in a web view whose content lives in a separate operating system process. The system can kill or freeze
that process while the application is inactive. The host reloads a product only when the platform reports that the
process ended: `webViewWebContentProcessDidTerminate` on iOS and `onRenderProcessGone` on Android. When the application
resumes after a loss that produced no such report, the host still shows the web view and holds the product's execution,
the page is blank or does not react, and nothing restores it until the user leaves the product and opens it again.

The host has no signal that the product's code is running. Every existing check is a platform callback about the
process, and none of them asks the product. A page whose process survives while its code no longer runs produces no
callback at all.

### Requirements

- **Detection:** the host learns that a product's code stopped running even when the platform reports nothing.
- **Effortless:** a product that uses the SDK is covered without writing a handler.
- **Shared:** the probe, its deadline and its verdict live in the core, so each host implements only the reload.
- **Compatible:** a product built before the probe existed is never reloaded for lacking it.
- **Harmless:** a product gains nothing by answering falsely or by not answering.
- **Preserving:** the host never discards the state of a running product without the user asking.

## Approach

The design has three parts:

- The probe call.
- When the host probes.
- What the host does with the verdict.

### Probe

`System` gains a host-initiated `ping` method with an empty request, an empty response and no error variants. It uses
the framing of [host-initiated calls with one response](../design/truapi-protocol.md#host-initiated-calls-with-one-response).
The generated client registers the handler when it connects and answers from the transport, so product code neither
sees nor overrides it. `ping` is available to every execution kind, App, Widget and Worker.

The core counts any frame correlated to the probe as an answer. A product whose SDK predates `ping` answers with the
`UnsupportedMessage` protocol error, which proves its code is running.

The core sends a first probe when an execution completes its handshake. An execution that does not answer it is marked
unprobed and is never probed again, because an SDK that drops unknown calls cannot be told apart from a lost product.

### Trigger

The core exposes one operation per product execution that sends a probe and resolves to a verdict. The deadline is core
policy and is the same on every host.

Verdicts of one probe:

| Verdict      | Condition                                                                             |
| ------------ | ------------------------------------------------------------------------------------- |
| Alive        | The product answered before the deadline.                                             |
| Unresponsive | The execution's connection is open and the deadline passed with no answer.            |
| Lost         | The execution has no connection, and the product opened none before the deadline.     |

A product that is running keeps its connection or opens a new one, so a busy page is unresponsive and never lost. A
transport that does not report its connection state never resolves to lost.

The host runs the operation for each execution that answered its first probe, when the application becomes active. An
execution that never completed a handshake, or is unprobed, always resolves to alive, so a page that cannot answer is
never reloaded by the probe. The platform's own termination callbacks keep working and reload without waiting for a
probe.

### Recovery

On a lost verdict the host reloads the execution through the path it already uses for a reported termination: the web
view loads the product again and the core tears down the old execution's calls and subscriptions. A reloaded product
starts from its entry point and restores what it needs from host storage, as after any restart.

On an unresponsive verdict the host keeps the execution and offers the user a reload in its own chrome. The offer goes
away when a later probe is answered.

The host reloads an execution at most once per activation. An execution that is lost again after its reload stays as it
is until the next activation or until the user reopens the product, so a product that never answers cannot hold the host
in a reload loop.

### Permission model

`ping` is called by the host, so it has no grant and no rejection. A product is untrusted and controls only its own
answer. Answering while broken leaves the product in the state it was already in, and not answering shows a reload
offer for that product only. The probe carries no data in either direction.

## Trade-offs

- A product whose process is frozen with its connection open is not reloaded automatically. The user reloads it from
  the offer.
- Each host adds a reload offer to its chrome.
- Considered and dropped: reloading on any unanswered probe, which discards the in-memory state of a page whose main
  thread is busy past the deadline.
- A product that answers the probe while its own code is stuck is not detected. The probe proves that the SDK's
  transport runs, not that the product works.
- The probe runs only on activation. A product lost while the application stays active is detected only by the
  platform's callbacks.
- Considered and dropped: a periodic heartbeat sent by the product, which costs battery and needs a timer the system
  throttles in the background.
- Considered and dropped: reusing the host-sent `handshake` as the probe. Every SDK already answers it, so it needs no
  wire change and no first probe, but it gives a codec negotiation a second meaning and cannot be told apart from a real
  renegotiation in traces.
- Considered and dropped: reloading every product on each activation, which discards the state of every healthy product.
