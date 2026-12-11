---
title: "Host Telemetry: One Table in the Core"
type: design
status: accepted
author: TarikGul
created: 2026-10-29
---

# Host Telemetry: One Table in the Core

![Host telemetry architecture](assets/host-telemetry.png)

## Summary

One table in the core decides which diagnostics may leave a device. Every host reads it rather than keeping its own copy. The table is exposed through a `#[uniffi::export]` function, so it reaches iOS and Android over the bindings that exist today with no new emitter and no change to the callback signature.

## Conventions

These are the standards for anything that sends telemetry from a host, and `AGENTS.md` points here for them. The last part shows what adding one looks like, and the rest of this document is the design these came out of.

**Logs, issues and metrics are three products, not three spellings of one.** Sentry stores and indexes a log line, a captured event and a gauge separately. A diagnostic line goes to the log sink, something that broke goes out as an event, and a device reading goes out as a gauge. Sending one as another leaves it unqueryable beside its own kind.

**A feature reports through the host's capture, never to Sentry.** An Android feature takes `HostEventCapture` and an iOS feature takes `HostEventRecording` or `IssueReporting`. A feature module that depends on the Sentry SDK is itself the defect, because it is a second place deciding what leaves the device.

**Tags are what a captured event is queried on.** Whatever a search, a dashboard or an alert needs to filter by belongs in tags. Extras carry the detail you read once you have already found the event, and `setExtra` is deprecated in favour of structured contexts, so detail that belongs together belongs on a context. On the log path tags and extras flatten into one namespace where everything is searchable and a key spelled as both resolves to the extra, so a mapping still puts what it filters on in tags and the event reads the same way in either product.

**Every captured event sets a fingerprint.** An event that sets none is grouped by the stack trace Sentry attaches, which splits one event name across several groups as its frames drift. One group per event name is the default, and an event supplies its own key only where its grouping is finer than its name, as an issue does on its flow and kind. A log line has no grouping at all, so a signal that leaves as a log is counted by name and its fingerprint never reaches Sentry.

**Severity says whether something broke, and that decides where the signal lands.** A flow that broke carries `error` and a lifecycle step carries `info`. `SentryHostEventRecorder` on iOS and `RealHostEventCapture` on Android send an info event to Sentry Logs and capture anything above it, so a mapping that picks a level is also picking which product its signal is queried in.

**The core's marker table decides what may leave the device.** A host matches a target against the table rather than keeping a list of its own, so the question of what is exportable is answered in one reviewable place.

**No free text in a tag.** A tag's value comes from a closed set the code already knows. `CriticalIssue` takes its flow and kind as `StaticString` so an interpolated value cannot become one, and the key a threshold diagnostic counts against stays on the device.

### Adding a signal

**A host event on Android.** The feature takes `HostEventCapture` by constructor injection, and the Hilt binding for it already exists, so there is nothing to wire. It takes `HostEventOriginProvider` as well. The capture call sits inside `runCatching { ... }.logFailure(...)`, so a telemetry failure cannot reach the feature it is watching. The event is built by an extension that reads `baseTags()` and `baseExtras()` off the origin, either on `HostEventOrigin` or on the feature's own domain event when it has one, as `GameReminderTelemetry.kt` does. `HostEvent` takes its level with no default, so every factory states whether its signal lands in logs or in issues. It lives beside the feature, and moves to `HostTelemetry.kt` in `:common` only once a second Gradle module raises it.

**A host event on iOS.** The feature takes `any HostEventRecording`, defaulted to `NoopHostEventRecorder()`, and the composition point passes `IssueMonitoringFactory.createHostEventRecorder()`. A feature left on the default builds, runs and sends nothing. The feature holds a `HostEventOrigin` and a monotonic clock, and maps its own domain event onto a `HostEvent` through `HostEvent.make`, which adds the shared tags for it. The level on that mapping is the routing decision, since info leaves as a log line and anything above it is captured, so a lifecycle step is looked for in logs. `record` takes an autoclosure, so a build without reporting support never builds the event at all. `GameReminderDiagnostics.swift` and `GameReminderEvent.swift` are the pair to read, one for the recording and one for the mapping. A flow that broke goes out as a `CriticalIssue` through `IssueReporting` instead, which is what carries `error` and groups on flow and kind. A signal the core's marker table names takes neither path: `HostMarkerReporter` offers what the host knows to `exportHostEvent` and builds the `HostEvent` from the record that comes back, so the name, the level and the grouping are the table's and nothing is added around them.

**Naming one, and testing one.** An event is named `host.<area>.<thing>`, and the name is spelled once in the code, as a constant or as the mapping that derives it, so a test can assert it rather than repeat the string. Every signal in the tree carries a unit test over the event it produces, asserting its name, its tags and its extras. The test pins the level along with them, because that is the field deciding which product the signal lands in. The Android ones add a second test proving the event is not built at all while capture is off, which is the whole reason the call is lazy.

**A core log line.** It starts as an entry in the `markers!` table in `rust/crates/truapi/src/markers.rs`, which carries a constant, its dotted target and its class. The call site then names that constant's `target` field.

```rust
/// A chain refused another follow because the node's budget is spent. Detail
/// names the chain and the budget, never an account or a call.
CHAIN_FOLLOW_BUDGET_REACHED = "truapi.chain.follow_budget_reached" => Export(Warn);

warn!(target: markers::CHAIN_FOLLOW_BUDGET_REACHED.target, "{line}");
```

A marker is `Local` unless its doc comment can say what the detail carries and why that may leave the device, and that comment is what a reviewer reads when deciding. A target the table does not list never reaches a host, though the console still prints it locally. The detail a host receives is cut to `HOST_SINK_DETAIL_MAX_CHARS`, so a line carrying a list gives each entry a share of that room rather than trusting the whole to fit.

**A metric.** A gauge today is a device reading raised by the host's own monitor, `DeviceReadingsMonitor` on iOS and `DeviceReadingsReporter` on Android, and neither surface is open to a feature. A number a feature wants to watch rides on an event instead, rather than through a second caller into Sentry. Counters ride on a context, which only a captured event carries, so a number on an info event goes in extras and arrives as a log attribute.

**Checking it once it ships.** A captured event is found in issues by its name, and an event that left at info is found in logs by the same name, which is both the body and the `event.name` attribute. Those log lines carry `tag` as `host.telemetry` while core and host-originated log lines carry a `truapi.` tag on that same attribute, so a query scoped to one namespace sees none of the other. The fingerprint is the name unless the event supplies a finer key, as an issue does on its flow and kind, so one captured name is one group, and a name arriving as several groups means the grouping key never reached Sentry. `host.platform`, `host.app_variant` and `host.native_app_version` are on every event from either host, and Android adds `host.app_flavor`. iOS sets them centrally in `HostEvent.make` while Android leaves each factory to call `baseTags()`, so an Android event missing them is a factory that forgot. Anything you cannot filter on in issues went to extras when it belonged in tags.

## Motivation

Writing the export rule once per host is the obvious shape, and it does not hold. The same rule has to exist in Swift and in Kotlin, with a restatement in the prose beside each of them, and nothing can compare the copies.

Three things follow from that.

**It grows with the host count.** Two hosts mean two copies. Desktop and dot.li make four, in three languages. Nothing in CI notices them diverging.

**Prefix matching exports by default.** Matching `truapi.chain.` and three sibling prefixes exports a marker added under one of them later, with no review and no test change. There are 48 distinct `truapi.*` markers, 45 of them in production.

**Collapsing severity at the boundary loses the alert.** A host that logs every exported marker at info makes `truapi.wire.undecodable_frame` and `truapi.chain.follow_budget_reached` arrive identically, so a core error cannot be alerted on. Host-originated lines keep their severity, so two lines under one tag namespace mean different things depending on who raised them.

The detail string is also built at the call site, so what a marker may carry is decided there rather than by its type. `logging::Account` and `logging::HostText` cover the two values that must not be written out whole, an account and a string a host handed the core, and both redact under `Display` and `Debug` so either sigil is safe to reach for. A value that holds an account inside it redacts in its own `Debug` for the same reason.

## The pipeline

A line travels two stages, and which one governs depends on who raised it.

```
 CORE (rust)                   BOUNDARY          HOST stage 1          HOST stage 2         SENTRY
 ---------------------------   ---------------   ------------------    -----------------    ------
 warn!/info!  --> HostSinkLayer --> on_core_log --> logCoreLine --> Timber / SwiftyBeaver --> logs
  truapi.* or WARN+, capped,      (2 strings)      the table gives     HostLogSinkTree /
  unlisted target refused                          the severity        HostLogSinkDestination
                                                                       tag "truapi." + INFO+
   only a marker the table exports reaches that last column

 an untargeted warn! or error! arrives under truapi.tracing.*, which the table
   keeps local, so it stops at the device log ---------------------> (device only)

 CoreEvent::emit --> HostSinkLayer --> on_core_event --> the host's own event sink --> logs
   a marker plus typed attributes, the same table deciding whether it leaves

 host-originated lines (truapi.auth, truapi.chain, truapi.payments, truapi.stack)
   join at stage 2 and never cross the boundary -----------------------> logs
```

For a core line the table is the decision. `logCoreLine` logs a marker at the severity the table gives it, and a marker the table does not list at debug, and every core line carries the same `truapi.core` tag, so stage 2 only executes what the table already chose.

## What this does not touch

For a host-originated line, stage 2 is the only gate there is. Those lines carry their own tags and their own severities, and nothing upstream filters them, which is why the two tag filters stay, the one in `HostLogSinkTree` and the one in `HostLogSinkDestination` beside its info `minLevel`.

Each tag sends at most 60 lines a minute, and each `truapi.core` marker 60 of its own, so one noisy tag or marker cannot hide the others. A core event counts against its marker, and on iOS a host event counts against its own name. A tag, marker or event name stuck in a loop therefore costs at most 60 lines a minute per device.

Both hosts count at the SDK's own gate, in `HostLogFilter`, which the SDK calls on every log whatever route reached the logger. A log carrying no tag this host writes is turned away there, so a line reaching the logger by a route nobody planned never leaves. The first line after a minute that dropped some carries the count as a `dropped` attribute rather than following an extra line, since emitting a log from inside the callback would re-enter it.

Android installs that gate in `SentryLogGate`, which starts the SDK itself so the gate is in place before the first log, and reads every other option from the manifest as the SDK does when it starts itself. A build whose manifest carries no DSN starts nothing.

A product's console output never reaches the sink. `ProductWebChromeClient` on Android and `JSEngineLogger` on iOS log it untagged at its own level. Only a testing build keeps it on the device, in the Android debug log or the iOS testnet log file, and a release build drops it. A product reports to its own Sentry project.

Telemetry also leaves through six senders, three on each host. iOS carries four protocols (`HostEventRecording`, `IssueReporting`, `HostLogSink`, `DeviceReadingsMonitoring`), and the first two reach the backend through one sender, which splits on level so a `CriticalIssue` leaves as a captured event and a lifecycle step leaves as a log. On Android the three are `HostProcessTelemetry`, `DeviceReadingsInitializer` and `SentryHostLogSink`, and both `HostLogSinkTree` and `CoreEventLogger` reach that last one through `HostLogSink`.

**The web host has no core-log channel at all.** `on_core_log` is declared in `native/callbacks.rs:37`, inside `truapi::native`, which is `#[cfg(not(target_arch = "wasm32"))]` at `lib.rs:898`. There is no `onCoreLog` in any TypeScript source, and `truapi-codegen` walks the `platform` modules, never `native`. So Desktop and dot.li receive no core diagnostics, under any design.

## Approach

The core owns a table of every marker it may address to a host, each saying whether it may leave the device and at what severity. What its detail may hold is the doc comment beside it, read by reviewers rather than by anything on a device. It exposes that table through a `#[uniffi::export]` function, the way `parse_navigate` at `native.rs:65-68` is already exposed, so it rides `uniffi-bindgen-cli` with every other binding and needs no new emitter and no new CI job. Each host reads it once at startup and matches a target exactly, instead of keeping a list of exported prefixes of its own.

Exact matching is what makes a marker local by default. A target the table does not hold stays on the device, so a marker added later cannot ship off-device until someone says what it carries. `HostSinkLayer` applies the same rule on the way out, and refuses a host-addressed target the table does not list.

The class is a property of the marker rather than of the line. `truapi.ws_bridge.*` carries typed attributes the table declares, so its detail cannot hold what we do not want and its class is fixed like every other one. Fixing it in the table is what keeps the decision out of the call site.

The table reaches Desktop and dot.li as a generated TypeScript module, emitted from the same list, because UniFFI cannot reach a host that runs in a browser. Nothing there reads it yet. They still have no core-log channel, and giving them one is separate work that should read this table rather than start a third copy.

## Interface

```rust
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum MarkerClass {
    /// Stays on the device.
    Local,
    /// May be shipped off-device, at the given severity.
    Export { severity: Severity },
}

#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum Severity { Warn, Error }

/// Every marker the core may address to a host, keyed by its dotted target.
/// A host reads this once and looks up each marker it is handed. A target the
/// map does not hold stays on the device.
#[uniffi::export]
pub fn core_markers() -> HashMap<String, MarkerClass> { /* ... */ }

/// The record to send for a host's own signal, or nothing where the table
/// keeps that marker on the device. The severity is the table's rather than
/// the caller's, and an attribute the table does not declare for the marker
/// is dropped while the signal is kept.
#[uniffi::export]
pub fn export_host_event(
    marker: CoreMarker,
    attributes: Vec<CoreAttribute>,
) -> Option<HostEventRecord> { /* ... */ }
```

`core_markers` answers about a marker the core raised and the host is relaying. `export_host_event` answers about a signal the host raised itself, which is why it takes attributes and hands back a record rather than a class: the table decides the severity and which of the offered attributes survive.

A host marker needs a target the table can hold. Every target is `truapi.`-prefixed, and a marker recording that something went normally carries no severity, so a host signal reaches this only once it is named in that space and is a warning or an error.

The table names its first of them for the product notification path. A booking that did not reach the system and the store together is an error, and one the host refused because its own store was full is a warning, so the two are separate entries. The cap counts every product's bookings together, so the refusal names which product was turned away and how many the store held. Severity belongs to the marker rather than the caller, so once a host reports through these the level is the table's rather than one each host picks for itself.

The map is the lookup itself rather than a list a host has to index, so the bindings carry no mirror of the registry struct: only the enums cross, as `[String: MarkerClass]` in Swift and `Map<String, MarkerClass>` in Kotlin.

`CoreMarker` crosses with them. It is a name per entry, emitted from the same list that emits the constants, so a host names a marker rather than spelling its target. A host therefore cannot ask about a target the table does not hold, and a misspelling is a compile error in Swift and Kotlin rather than a report that never arrives.

The web hosts read the same table as `CORE_MARKERS`, a `ReadonlyMap<string, MarkerClass>` that `@parity/truapi-host/markers` exports. It is its own entry point so a package that decides what to forward depends on the table alone and not on the host runtime. `truapi-codegen` links against the registry and writes it out, so the UniFFI surface and the TypeScript one are two spellings of one list.

What a marker may carry is declared on its entry rather than left to prose. The declaration does not cross to a device: it is read inside the core, by the event builder for the core's own facts and by `export_host_event` for a host's, so both are held to one list. The reasoning behind a declaration stays as the doc comment on the entry, for reviewers.

A set several markers share is declared once and named by each of them, which is what `HOST_ORIGIN` is. It holds which host a signal came from, the platform, the build of the app, its version, the system under it and which run of the app raised it, so a marker a host raises keeps the fields a query groups by without restating them. The two hosts do not hold the same set, so a field one has no equivalent of is absent from its signals rather than empty. Every key in it is text or a count rather than a label, because a label is a standing claim that the core wrote the value in its own source, and `export_host_event` reads an attribute's kind from the shape of the value a host handed it. The bound and the escaping each host string passes through is what stands in for that guarantee.

An unregistered target is caught three times over, in this order:

| Where | What happens |
|---|---|
| compile time | every call site names a table entry, a constant in the core and a `CoreMarker` on a host, so a misspelled marker does not build |
| `admits_host_marker` | a target the table does not list is refused on either way out of the core, a literal or a runtime-built one alike |
| host | a target absent from the table it read is treated as `Local` |

That predicate is what actually enforces it for a target built at runtime. The names make a typo a build failure rather than a silent drop, on both sides of the bindings. The host check backstops the map, which is keyed by target and so survives bindings older than the core. A name crosses as its position in the table, so the host event path relies on the bindings and the core being built together, which is what shipping them in one artifact gives it.

**What the table decides.** A marker absent from it is local, because lookup is exact. `MarkerClass::Export { severity }` is what keeps a core error an error at Sentry rather than flattening it to a warning. The rule exists once, in the core, whatever the host count.

The two tag filters stay. They are the only gate on host-originated lines such as `truapi.payments`, which the core table says nothing about. Deleting them would ship every host debug line on any tag.

## Core events

A marker can name the fields it carries instead of writing them into a detail line. `CoreEvent` builds one in the core and `HostCallbacks::on_core_event` hands it to a host, which gives its reporter attributes it can group and filter by rather than prose it can only store.

```rust
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct CoreAttribute {
    pub key: String,
    pub value: CoreAttributeValue,
}

#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum CoreAttributeValue {
    Text { value: String },
    Count { value: u64 },
    Flag { value: bool },
}

// Any marker the table lists.
CoreEvent::new(markers::SOME_MARKER)
    .text("outcome", "sent")
    .count("age_ms", age)
    .flag("money_moved", true)
    .emit();
```

Keys are `&'static str` on the builder, so a key is written in the core's own source and nothing at a call site can build one from runtime text. A value is a label, a count, or a condition. A label may be a runtime identifier such as a provider, an asset or a dotNS name, which is why the type cannot be `&'static str` too, so the rule for those is the gate rather than the signature: the caller admits a short plain value and collapses anything else to a fallback, the way an unlisted provider is `other` and an untrusted product is `third_party`. Free text a provider, a product or a manifest wrote goes through that gate or it does not go, for the same reason it does not belong in a detail line.

One marker table gates both paths. `admits_host_marker` is the single predicate the tracing layer's filter and `CoreEvent::emit` ask, so a marker nobody declared reaches a host on neither, and the class the table carries decides what a host may do with an event exactly as it does for a line.

`CoreEvent::emit` writes to the core's own console before it consults the sink, under the live level and at the level the marker's class carries, so a marker reads the same on a build that installs no sink. The browser host and the CLI reach a marker only that way. It also holds the reentrancy flag across the sink call and honours it on the way in, so a host whose two callbacks share one lock cannot be re-entered from inside either.

An attribute the core builds is bounded by `CORE_EVENT_TEXT_MAX_CHARS`, one a host hands over by the bound the core puts on any host string, and an event by `CORE_EVENT_MAX_ATTRIBUTES` either way. The second bound is about cardinality rather than size: a host indexes these, so an event that grew a key per iteration would cost its marker whatever a host can group by, not just its own line.

`HostBridge` defaults the callback to nothing on both hosts, so a host carries structured traffic once it says it wants it.

Both apps send a marker the table exports to Sentry at the table's severity, as a log whose body is the marker, tagged `truapi.core`, with each attribute beside the tag. A marker the table keeps local or does not list never reaches Sentry. On Android both bridges call one injected `CoreEventLogger`, which writes the event to the device log at debug and hands an exported marker to `HostLogSink`, bound to `SentryHostLogSink`. `HostLogSinkTree` forwards the lines it matches to that same sink, so Sentry logs there leave from one place. On iOS both bridges call `logCoreEvent` on the logger they already hold, typed `CoreEventLoggerProtocol`. It logs the event as a `[truapi.core]` line at the marker's level, or at debug when the marker is not exported, and carries the attributes as SwiftyBeaver context. `HostLogSinkDestination`, the one destination that holds the `HostLogSink`, forwards that line at info and above as the marker with the attributes as fields.

## Trade-offs

The cost is that every new marker has to be registered, which the author cannot skip because an unregistered target does not compile. That is deliberate: it is the same friction that stops a marker shipping off-device without anyone saying what it carries.

A host has to call the function to hold the table at all, so a host that never calls it holds no policy. Carrying the class on the callback itself would make that impossible to miss, at the cost of a boundary signature every conformer and test double would follow. There is no per-host fallback underneath it, which is the real weakness here and worth stating.

The benefit is that the number of places the rule is written stays at one as hosts are added, and that a marker is local until someone states otherwise rather than exported until someone notices.

## Funding events

Funding's flow facts leave the core as core events under markers the table keeps on the device, so each app's `onCoreEvent` sink writes them to its own log at debug and they go no further. The exceptions are the faults, which are exported and reach Sentry through the gates the hosts already have. No host code is written for them beyond that sink. The apps log only their own UI events, named `host.funding.*`, through their own recorders.

**The markers.** Each fact is a `truapi.funding.*` entry in the `markers!` table, `Local`, except `truapi.funding.ended_unexpectedly`, which is `Export(Error)` so a fault can be alerted on. What the store keeps between runs, and what a provider answered that does not fit, sit under `truapi.funding_store.` and `truapi.funding_provider.` instead, because they carry no session and no reference. The table gates the event path as it does the log path, so a local entry reaches a host's own log and nothing beyond it, and an entry missing from the table reaches no host at all. Each entry declares the attributes it carries, and its doc comment says the closed set each takes.

| Marker | Logged when |
|---|---|
| `overlay_opened` | the overlay opens on a new session |
| `overlay_closed` | it closes: started, dismissed or failed, and how far the user got |
| `quotes_settled` | every provider asked for a quote request answered, or a newer request replaced it |
| `provider_chosen` | the session is handed to a provider on a quote: its rank, fee and time buckets |
| `provider_took` | the provider's worker takes the session, or first fails to |
| `step_reached` | a milestone (received, added, sent) is first reached |
| `status_flag` | taking longer, retrying or retrying a payout first shows |
| `ended`, `ended_unexpectedly` | the provider is done with the session: outcome and reason class |
| `cancel_requested` | the user asks to cancel |
| `cancel_answered` | the provider answers a cancel, or its worker first fails to |
| `cancel_confirmed` | the user answers a cancel offer |
| `frame_requested`, `frame_opened`, `frame_closed` | a provider's screen is asked for, opened, and closed, or dropped before the user opened it |

Each is emitted once, on a change a commit stored or on the call that made it, never on loading sessions after a restart.

**The attributes.** A fact is a `CoreEvent` carrying its own attributes, then `funding.ref`, a random per-session label, the session's labels (direction, opener, first-party product or `third_party`, rail, listed provider, asset and network when a compiled-in list of known ids names them, amount bucket) and the session's `age_ms`. Labels are text, conditions such as `money_moved` are flags, and counts and durations are counts, left off when unknown rather than sent as zero. The facts are built in `runtime/funding_telemetry.rs` on `CoreEvent`'s own builder, whose `label` takes a value only from a closed enum or fixed bucket, so a string a provider, a product or a manifest wrote cannot become one. The runtime-built labels (provider, product, asset, network) pass the gate described under core events or collapse to `other`, `third_party` or `none`. Asset and network are strings a provider's manifest wrote, so they are tagged only when a small list of known ids beside the builder names them (`usdt`, `usdc`, `dot`, `polkadot`, `polkadot-asset-hub`, `paseo` and the like) and are `other` otherwise; the product-sdk asset catalog replaces that list later.

```
[truapi] INFO truapi.funding.overlay_opened amount_preset=true funding.ref=V1StGXR8_Z5jdHi6 direction=in opener=host product=none rail=none provider=none asset=none network=none amount_bucket=50-100 age_ms=0
```

That is the core's own console line; a host receives the same as typed attributes.

**Privacy.** No fact carries a session's intent, a quote, transaction or reference id, an address, an exact amount, fee or limit, a provider's own text, or a URL. Amounts are CASH buckets (`<10` to `5k+`), fees basis-point buckets, and a country only its region: `eu`, `uk`, `us`, `other`, or `unset`. The reference is drawn at random per session and kept in memory only, so it joins a session's facts without leading back to the session; a session resumed after a restart draws a new one. Funding's own warnings stay on the device, and the store and provider faults that do leave carry no session labels and no reference either.

**Production.** The hosts' Sentry logs send nothing from release builds, and there is no consent screen behind it. Funding telemetry from production needs consent and a policy decision first.

## Open questions

1. Does the registry belong beside the logging layer in `truapi`, or in the `truapi::platform` module with the other host-facing contracts?
2. Do metrics want the same treatment that events have, or is a count on an event enough? Funding's measures are counts on its core events for now.
3. When Desktop and dot.li get a core-log channel, does it carry the class on each line or read the table the way the native hosts do?

## Delivery

The Rust table lands first, then iOS and Android read it and their own lists go with it. Desktop and dot.li read the same table once they have a core-log channel to carry it on. Tracked on #1796, which carries a task per host alongside the Rust ones.
