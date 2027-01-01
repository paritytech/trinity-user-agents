---
title: "QuickJS product workers on Mobile"
owner: "Ruslan Rezin"
status: draft
---

# RFC — QuickJS product workers

## Summary

Native hosts run a product's worker executable in QuickJS instead of a hidden web view. On iOS and Android, QuickJS is
compiled to WebAssembly, translated to C by wasm2c and compiled into the app, so a fault in the engine stays inside the
worker's own memory without a process of its own. Workers get the same small JavaScript environment on both, and
products keep using `@parity/truapi` unchanged.

## Motivation

The [Product Manifest Format](product-manifest.md) defines the worker as a product's single background process, and
[Worker Lifecycle](worker-lifecycle.md) says when it runs. On iOS and Android that process is a hidden web view today,
which fails the lifecycle in three ways:

- The system reclaims a web view's content process apart from the app, on iOS whenever the app is in the background, so
  a referenced worker dies with no signal to the host.
- A web view costs about 13 MiB per worker on an iPhone XS, 7.8 MiB on an Android phone and 17 MiB on a Mac, most of it
  in its content process, and iOS caps how many content processes an app may hold.
- The host cannot cap a web view's memory or stop a script that does not return.
- A WebSocket channel between the web view and the Core is inefficient and vulnerable because it is visible to all apps on the device.

### Requirements

1. **Contained.** A memory-safety bug in the JavaScript engine cannot read or write host memory outside the worker.
2. **Bounded.** The host caps each worker's memory and the CPU time of each turn.
3. **Resident.** A worker runs inside the app's own process, so it lives exactly as long as the host keeps it.
4. **Uniform.** A worker gets the same JavaScript environment on every native host.
5. **Additive.** Nothing is added to the TrUAPI protocol, and products need no change.

## Approach

The design has three parts:

- **Environment**: what a worker script can use.
- **Transport**: how frames reach the core.
- **Engine**: what runs the script and how it is contained.

### Environment

The worker's entry module and everything it imports load as ES modules from the worker executable's directory. A
specifier resolves only to a file inside that directory, and a bare specifier fails, so a product bundles its
dependencies. The global object offers timers, `queueMicrotask`, `console`, `performance.now`, `crypto.getRandomValues`,
`TextEncoder` and `TextDecoder`, `URL` and `URLSearchParams`, `Event` and `EventTarget`, `AbortController` and
`AbortSignal`, `fetch`, `Intl.DateTimeFormat`, and the transport, beside what QuickJS has itself, which includes
`DOMException`, `atob` and `btoa`.
`window` is the global object, as in Polkadot Desktop's worker sandbox, so a product built against a published
client finds the transport without a rebuild. The DOM, Web Storage, IndexedDB and `WebAssembly` are undefined, because a
library that finds `window` guards each of them with `typeof` before use. `WebSocket`, `XMLHttpRequest` and
`EventSource` are defined and throw `ApiUnavailableError` when called. State that must survive a stop goes through host
storage, as [Worker Lifecycle](worker-lifecycle.md) requires.

### Time

A `Date` reads local time in the device's time zone, with its summer time. QuickJS asks its C library for that, and
the library inside the wasm module has no time zones, so the module's `localtime_r` is linked to an import that the
sandbox answers from the process. QuickJS has no `Intl`. The worker has `Intl.DateTimeFormat` and no other part of it,
because the cards products draw ask it how the device shows time. The other parts stay undefined, so a library that
looks for one before use takes the path it has for an engine without it. `Intl.DateTimeFormat` answers
`resolvedOptions`, `format` and `formatToParts`, and `toLocaleString`, `toLocaleDateString` and `toLocaleTimeString`
of a `Date` format with it. It writes English as a browser does for `en-US`, whichever locale the script names, with
a plain space before `AM` and `PM` where a browser writes a narrow one, and it names the device's time zone by its
distance from GMT. Its hour cycle is the device's unless the script asks for one. The host passes that setting and
the name of the time zone when the worker starts, so a change of either shows in a worker started after it, while the
local time of a `Date` follows the process at once. The formatter has the device's time zone and UTC, and throws
`RangeError` for any other and for an option it cannot follow, such as `era`, since the worker holds no data for
them.

### Requests

`fetch` hands each request to the core, which makes it outside the worker and gives the outcome back as a turn of its
own, like a frame or a timer. The core holds a request to the product's `RemotePermission::Remote` grants, the rule a
request from its web view is held to, and refuses one to any other host before anything is sent. It follows redirects
itself and asks the same question about every address on the way. The host makes each single request through
`WorkerHttpClient`, with `URLSession` on iOS: without cookies, stored credentials or a cache, and without following
redirects. The core does not rely on what the script checked: it refuses a method or a header that is not well formed,
and leaves out the headers the Fetch standard forbids a script to set, such as `Host` and `Cookie`. A request body and
a response body may each be 8 MiB, and a worker may have 16 requests unanswered,
counting those it aborted. A response is delivered whole, so `Response.body` is `null` and there are no streams, and
only `redirect: "follow"` is supported.

### Transport

The core opens one in-process frame channel per worker execution and carries the same frames a web view exchanged. The
worker finds the channel as `window.__HOST_API_TRANSPORT__`, where `getClientSync()` in `@parity/truapi` looks for it.

### Engine

On iOS and Android, QuickJS-NG and the environment code are compiled to `wasm32`, translated to C by wasm2c with an
explicit bounds check on every load and store, and compiled into the core with every core build. Only the engine is
built in. A product's worker code is data the host loads at run time; QuickJS compiles it to its own bytecode and
interprets it inside the sandbox, so nothing is compiled to native code at run time. Each
worker is a new instance of the same module, with its own linear memory, in the app's own process. Hosts without a
phone's constraints, such as desktop tools and tests, may run the same environment code on natively compiled QuickJS
behind the same engine interface in the core.

Two layers contain a worker. QuickJS enforces limits from inside and turns them into errors a script can handle. The
wasm boundary enforces them from outside, so they hold even when a bug in QuickJS ignores its own.

```mermaid
flowchart TB
  subgraph app["App process"]
    core["Core: worker host"]
    subgraph instance["wasm2c instance, one per worker"]
      subgraph memory["Linear memory: every load and store checked, growth capped at the worker's limit"]
        subgraph runtime["QuickJS runtime: memory limit, interrupt handler"]
          product["Product worker code"]
        end
      end
    end
  end
  product -- "frames, timers, module loads, fetch" --> imports["Host imports"]
  imports -- "pointers and lengths checked against linear memory" --> core
```

| Concern            | QuickJS, from inside                                                | wasm boundary, from outside                                                               |
| ------------------ | ------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| Memory             | A memory limit a little below the worker's: catchable out-of-memory | Linear memory cannot grow past the worker's limit; an access past its current size traps  |
| Stack              | None: QuickJS cannot measure its stack inside wasm                  | A call depth limit: a trap the script cannot catch                                        |
| Time               | The interrupt handler checks the turn budget and stops the script   | None                                                                                      |
| A fault in QuickJS | Not contained                                                       | Reads and writes only the worker's own memory; a trap ends the worker and the app runs on |

The compiled worker module declares no maximum memory of its own. The host gives each worker one: the heap limit of its
script and a fixed amount for the engine beside it. The host may choose that limit per worker, for example from what a
product's manifest says it needs. The runtime allocates only the memory a worker has grown to and reserves no address
space for the maximum. A grow reallocates, which can move and copy the memory, so it can briefly need the old and the
new size together. A worker's memory does not shrink before the worker ends. A turn is the work one inbound frame, one
timer or one job queue drain causes. Each turn has a CPU time budget, measured on the worker's thread so a suspended app
does not spend it. On a trap or a budget overrun the host frees the worker's instance and counts a crash; the app and
its other workers keep running. The host keeps a worker's pending timers outside the worker's memory. A worker that sets
a timer while 10,000 are pending is ended and counted as a crash too.

## Measurements

Every engine replayed the same 401-frame conversation, recorded from the real `@parity/truapi` client rendering the
playground's renderer tree, and returned every reply byte for byte. Medians; memory is the growth of the app's footprint
per live worker across ten, plus, for a web view, its content process.

On an iPhone XS (A12, the oldest supported iPhone), iOS 18.7:

| iPhone XS                   | QuickJS native   | wasm2c, bounds checks        | WKWebView                    | Boa                  | wasmi                   |
| --------------------------- | ---------------- | ---------------------------- | ---------------------------- | -------------------- | ----------------------- |
| Contains an engine fault    | no               | yes                          | content process              | prevents most (Rust) | yes                     |
| Render round trip p50 / p95 | 0.37 / 0.46 ms   | 0.72 / 0.75 ms               | 0.66 / 0.86 to 1.19 ms       | 1.59 / 2.76 ms       | 9.1 / 9.4 ms            |
| Start to idle               | 14 ms            | 24 ms                        | 69 to 87 ms, 346 ms at first | 118 ms               | 203 ms                  |
| Memory per worker           | 1.9 MiB          | 2.5 MiB                      | about 13 MiB                 | 3.1 MiB              | 3.5 MiB                 |
| Memory cap                  | heap limit       | catchable out-of-memory      | none                         | none                 | catchable out-of-memory |
| Out-of-bounds read          | reads app memory | traps, a fresh worker starts | content process              | not testable         | not run                 |

Inside an Android app on a Galaxy A26 (Exynos 1380), Android 16, with the WebView the app runs workers in today:

| Galaxy A26                  | QuickJS native   | wasm2c, bounds checks  | wasm2c, guard pages    | WebView                      | Boa            | wasmi          |
| --------------------------- | ---------------- | ---------------------- | ---------------------- | ---------------------------- | -------------- | -------------- |
| Render round trip p50 / p95 | 0.59 / 0.73 ms   | 1.29 / 1.35 ms         | 0.72 / 0.82 ms         | 0.89 / 1.50 ms               | 4.06 / 11.7 ms | 10.4 / 10.5 ms |
| Start to idle               | 24 ms            | 41 ms                  | 25 ms                  | 41 to 48 ms, 293 ms at first | 216 ms         | 287 ms         |
| Memory per worker           | 2.0 MiB          | 2.45 MiB               | 2.4 MiB                | about 7.8 MiB                | 6.3 MiB        | 3.6 MiB        |
| Out-of-bounds read          | reads app memory | traps, the app runs on | traps, the app runs on | renderer process             | not testable   | not run        |

- Both phones pay about twice native QuickJS in CPU for the boundary, and about 0.5 to 0.6 MiB more per worker.
- The turn budget is enforced inside the sandbox, so a worker that first exploits an engine fault can disable it and
  keep a thread busy; the host can then only abandon the thread and count a crash.
- An Android isolated process would contain even code execution in the engine and could be killed, but needs a service,
  a Binder relay and a standalone engine library; wasm2c in the app gives Android the same boundary as iOS without IPC.
- Guard pages run at about 1.3 times native but reserve 8 GiB of address space per worker. An iPhone XS grants no such
  reservation without the Extended Virtual Addressing entitlement; 64-bit Android grants it, and guard pages work there
  inside the app.
- Native QuickJS inside the app is the fastest option and has no boundary, but any memory bug inside QuickJS allows malicious product access host's memory.
- A web view renders slightly faster than wasm2c on the iPhone XS, because its content process has a JIT, but starts a
  worker three times slower and costs about five times the memory.
- Boa prevents most engine faults by being written in Rust, but renders at four to seven times and starts at eight to
  nine times native QuickJS, cannot cap memory or interrupt a script, and needs a slower value representation on
  Android.
- wasmi is an audited interpreter with the same boundary, at 17 to 25 times native render time and a 200 to 290 ms
  start.
- Cranelift compiles wasm close to native speed, but needs a JIT, which iOS forbids, and takes 2.3 s to compile the
  module on an Android phone.
- The iOS and Android core builds need wasi-sdk and WABT and compile about 13 MB of generated C.