---
title: "Product health check"
owner: "@filvecchiato"
status: draft
---

# RFC — Product health check

## Summary

A probe is one host-initiated TrUAPI call that the product's SDK answers with no product code. The host probes every
connected product execution when the application becomes active, and reloads an execution that does not answer before
the deadline.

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

The core exposes one operation per product execution that sends a probe and resolves to a verdict of alive or lost. The
verdict is lost when the deadline passes with no answer, or when the transport cannot deliver the probe. The deadline is
core policy and is the same on every host.

The host runs the operation for each execution that answered its first probe, when the application becomes active. An
execution that never completed a handshake, or is unprobed, always resolves to alive, so a page that cannot answer is
never reloaded by the probe. The platform's own termination callbacks keep working and reload without waiting for a
probe.

### Recovery

On a lost verdict the host reloads the execution through the path it already uses for a reported termination: the web
view loads the product again and the core tears down the old execution's calls and subscriptions. A reloaded product
starts from its entry point and restores what it needs from host storage, as after any restart.

The host reloads an execution at most once per activation. An execution that is lost again after its reload stays as it
is until the next activation or until the user reopens the product, so a product that never answers cannot hold the host
in a reload loop.

### Permission model

`ping` is called by the host, so it has no grant and no rejection. A product is untrusted and controls only its own
answer. Answering while broken leaves the product in the state it was already in, and not answering reloads only that
product, once per activation. The probe carries no data in either direction.

## Trade-offs

- A page whose main thread is busy past the deadline is reloaded although it is running, and loses its in-memory state.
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

## Open questions

- Should a Worker execution be probed on activation, or only when a holder next takes a reference to it under the
  [worker lifecycle](worker-lifecycle.md)?
