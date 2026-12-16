---
title: "Product health check"
owner: "@filvecchiato"
status: draft
---

# RFC — Product health check

## Summary

The host pings every product execution when the application becomes active. It reloads an execution whose connection is
gone and offers the user a reload for one that is connected and does not answer.

## Motivation

The system can kill or freeze a product's web view process while the application is inactive. The host reloads a product
only when the platform reports that the process ended, so after an unreported loss the page stays blank until the user
reopens the product.

### Requirements

- **Detection:** the host learns that a product stopped running when the platform reports nothing.
- **Effortless:** a product that uses the SDK writes no handler.
- **Shared:** the probe and its verdict live in the core, and each host implements only the reaction.
- **Compatible:** a product built before the probe existed is never reloaded for lacking it.
- **Preserving:** the host never discards the state of a running product without the user asking.

## Approach

### Probe

`System` gains a host-initiated `ping` with an empty request and response, framed as a
[host-initiated call with one response](../design/truapi-protocol.md#host-initiated-calls-with-one-response). The
generated client answers it from the transport, so product code never sees it.

Any frame correlated to the probe is an answer, including the `UnsupportedMessage` error of an SDK that predates `ping`.
The core probes once after the handshake, and an execution that does not answer is never probed again.

### Verdict

The core sends the probe and resolves to a verdict. The host asks for one per execution when the application becomes
active.

Verdicts and the host's reaction:

| Verdict      | Condition                                                         | Reaction                        |
| ------------ | ----------------------------------------------------------------- | ------------------------------- |
| Alive        | The product answered before the deadline.                         | None.                           |
| Unresponsive | The connection is open and the deadline passed with no answer.    | Offers the user a reload.       |
| Lost         | No connection, and the product opened none before the deadline.   | Reloads, once per activation.   |

A running product keeps its connection or opens a new one, so a busy page is unresponsive and never lost. The reload
uses the path of a reported termination.

### Permission model

The host calls `ping`, so it has no grant and no rejection. The probe carries no data, and a product that does not
answer affects only itself.

## Trade-offs

- A product frozen with its connection open is reloaded only by the user.
- Each host adds a reload offer to its chrome.
- A product lost while the application stays active is detected only by the platform's callbacks.
- Considered and dropped: reloading on any unanswered probe, which discards the state of a page whose main thread is
  busy.
- Considered and dropped: reusing the host-sent `handshake`, which every SDK already answers but gives codec negotiation
  a second meaning.
- Considered and dropped: a heartbeat sent by the product, which needs a timer the system throttles in the background.
