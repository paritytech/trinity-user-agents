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

One table in the core decides which diagnostics may leave a device. Every host reads it rather than keeping its own copy. The table is exposed through a `#[uniffi::export]` function, so it reaches iOS and Android over the bindings that exist today with no new emitter and no change to the callback signature. A marker the core raised leaves as a log, a marker a host raised leaves as a captured event, and either way it also goes on the trail a crash carries.

## Conventions

These are the standards for anything that sends telemetry from a host, and `AGENTS.md` points here for them. The last part shows what adding one looks like, and the rest of this document is the design these came out of.

**Logs, issues and metrics are three products, not three spellings of one.** Sentry stores and indexes a log line, a captured event and a gauge separately. A marker the core raised goes to the log sink, a marker a host raised goes out as a captured event, and a device reading goes out as a gauge. Sending one as another leaves it unqueryable beside its own kind. A breadcrumb is none of the three. It is a field on an event rather than a product, which is why the trail has a convention of its own below.

**A feature reports through the host's own reporter, never to Sentry.** A feature on either host takes `HostMarkerReporter` for a signal the table names, and an iOS feature takes `IssueReporting` for a flow that broke. One iOS package is the exception: `Materials` records `host.materials.node_plain` through `HostEventRecording`, naming it and choosing its level itself, so it is the one signal in the tree the table does not decide. A feature module that depends on the Sentry SDK is itself the defect, because it is a second place deciding what leaves the device.

**Tags are what a captured event is queried on.** Whatever a search, a dashboard or an alert needs to filter by belongs in tags. Extras carry the detail you read once you have already found the event, and `setExtra` is deprecated in favour of structured contexts, so detail that belongs together belongs on a context. A marker's attributes decide this for it: the table declares each one as text, a count or a flag, text becomes a tag and the other two become extras, so what a query filters on is settled in the table rather than per host. On the log route every attribute flattens into one searchable namespace, which is why one declaration reads the same way in either product.

**Every captured event sets a fingerprint.** An event that sets none is grouped by the stack trace Sentry attaches, which splits one event name across several groups as its frames drift. One group per event name is the default, and an event supplies its own key only where its grouping is finer than its name, as an issue does on its flow and kind. A log line has no grouping at all, so a signal that leaves as a log is counted by name and its fingerprint never reaches Sentry.

**Who raised a signal decides which product holds it, and a signal with no severity has no route at all.** A marker the core raised reaches Sentry Logs under the `truapi.core` tag, at the severity the table carries. A marker a host raised is captured as an event and read in issues. Nothing chooses between the two at a call site and no level routes between them: `Severity` in the table is `Warn` or `Error`, `HostEventLevel` on Android is `WARNING` or `ERROR`, and a step that merely went normally carries neither, so it can never be named in the table and never leaves the device.

**The core's marker table decides what may leave the device.** A host matches a target against the table rather than keeping a list of its own, so the question of which marker is exportable is answered in one reviewable place.

**An issue carries a trail, and only an exported marker is on it.** A gate on the SDK admits one category, `truapi.marker`, and the automatic sources are switched off beside it, so a source those switches miss or that someone turns back on later trails nothing. A crumb carries the marker as its message and the attributes the table declared for it, which is the material the event itself carries, so a trail holds no request URL, no screen name and nothing a person typed.

**No free text in a tag.** A tag's value comes from a closed set the code already knows. `CriticalIssue` takes its flow and kind as `StaticString` so an interpolated value cannot become one, and the key a threshold diagnostic counts against stays on the device.

### Adding a signal

**A host signal on Android.** The feature takes `HostMarkerReporter` by constructor injection, and the Hilt graph already provides it, so there is nothing to wire. It calls `report(CoreMarker.SOME_MARKER, attributes)` and chooses nothing else: the table gives the name, the severity and which of the offered attributes survive, and answers nothing at all for a marker it keeps on the device. The reporter adds this build of this app from `HostEventOrigin`, wraps the call in `runCatching { ... }.logFailure(...)` so a telemetry failure cannot reach the feature it is watching, and asks the core inside the capture's lambda so a build with capture off never crosses the boundary. `ProductNotificationTelemetry.kt` and `ProductPaymentTelemetry.kt` are the pair to read.

**A host signal on iOS.** The feature holds a `HostMarkerReporter`, built at the composition point from `IssueMonitoringFactory.createHostEventRecorder()`, `IssueMonitoringFactory.createHostBreadcrumbRecorder()` and `HostEventOrigin.current`, and calls `report(.someMarker, attributes:)`. As on Android it chooses the marker and what it knows about it, and nothing more. `record` takes an autoclosure, so a build without reporting support never asks the core at all, and the trail is written inside the reporter rather than inside the recorder, so only a record the table returned reaches it. `ProductNotificationDiagnostics.swift` and `ProductPaymentDiagnostics.swift` are the pair to read. A flow that broke, rather than a signal the table names, goes out as a `CriticalIssue` through `IssueReporting`, which carries `error` and groups on flow and kind.

**Naming one, and testing one.** A host marker is named by its entry in the table, so nothing on a host spells one and a misspelling does not build. A `CriticalIssue` is named `<flow>.<kind>` from the two static strings it was given. Every signal in the tree carries a unit test over the event it produces, asserting its name, its level, its tags and its extras. The iOS tests assert the crumb beside each signal, and the Android tests cover the crumb once over the writer itself. Each host also pins a marker the table keeps on the device, proving it reaches neither the event nor the trail, because that branch is the one a test set otherwise misses. The Android tests add one proving the event is not built at all while capture is off, which is the whole reason the call is lazy.

**A core marker.** It starts as an entry in the `markers!` table in `rust/crates/truapi/src/markers.rs`, which carries a constant, its dotted target, its class and what it may carry. An exported marker is raised as a `CoreEvent`, which is what puts it on the trail as well as in logs. A local marker may instead name the constant's `target` field from a tracing macro, which reaches the device log alone.

```rust
/// A chain refused another follow because the node's budget is spent.
/// Carries `chain`, `held` and `budget`, then counts over the follows
/// holding a slot. Never an account, a call or a product: the follows
/// themselves are named only on the device.
CHAIN_FOLLOW_BUDGET_REACHED = "truapi.chain.follow_budget_reached" => Export(Warn)
	carries {
		"chain": Text, "held": Count, "budget": Count, "oldest_open_s": Count,
		"idlest_call_s": Count, "never_called": Count, "dropped": Count, "calls": Count,
	};

CoreEvent::new(markers::CHAIN_FOLLOW_BUDGET_REACHED)
	.text("chain", chain)
	.count("held", held)
	.count("budget", budget)
	.emit();
```

A marker is `Local` unless its doc comment can say what the detail carries and why that may leave the device, and that comment is what a reviewer reads when deciding. A target the table does not list never reaches a host, though the console still prints it locally. The detail a host receives is cut to `HOST_SINK_DETAIL_MAX_CHARS`, so a line carrying a list gives each entry a share of that room rather than trusting the whole to fit.

**A metric.** A gauge today is a device reading raised by the host's own monitor, `DeviceReadingsMonitor` on iOS and `DeviceReadingsReporter` on Android, and neither surface is open to a feature. A number a feature wants to watch is declared as a count on its marker instead, rather than sent through a second caller into Sentry. It arrives as an extra on the captured event, or as an attribute on the log line where the core raised the marker.

**Checking it once it ships.** A host marker is found in issues by the marker itself, which is the event's name and its grouping key, so one marker is one group and a marker arriving as several groups means the key never reached Sentry. Those events carry `host.telemetry` as their logger. A core marker is found in logs by the same spelling, which is the body, under `tag` as `truapi.core`, so a query scoped to one of the two sees none of the other. `host.platform`, `host.app_variant`, `host.os_version`, `host.native_app_version` and `host.app_build` are on every host marker from either host, because the table's shared origin group declares them and the reporter offers them on every call. iOS adds `host.launch_id` and Android adds `host.app_flavor`, since neither host has an equivalent of the other's. Text is indexed and a count is not, so a field you cannot filter on in issues was declared as a count rather than as text.

## Motivation

Writing the export rule once per host is the obvious shape, and it does not hold. The same rule has to exist in Swift and in Kotlin, with a restatement in the prose beside each of them, and nothing can compare the copies.

Three things follow from that.

**It grows with the host count.** Two hosts mean two copies. Desktop and dot.li make four, in three languages. Nothing in CI notices them diverging.

**Prefix matching exports by default.** Matching `truapi.chain.` and three sibling prefixes exports a marker added under one of them later, with no review and no test change. The table holds 82 markers today, 36 of them exported, and it grows every time the core learns to say something new.

**Collapsing severity at the boundary loses the alert.** A host that logs every exported marker at info makes `truapi.wire.undecodable_frame` and `truapi.chain.follow_budget_reached` arrive identically, so a core error cannot be alerted on. Severity has to belong to the marker for either to be worth sending.

The detail string is also built at the call site, so what a marker may carry is decided there rather than by its type. `logging::Account` and `logging::HostText` cover the two values that must not be written out whole, an account and a string a host handed the core, and both redact under `Display` and `Debug` so either sigil is safe to reach for. A value that holds an account inside it redacts in its own `Debug` for the same reason.

## The pipeline

A signal travels one of three routes, and which one it takes depends on who raised it and whether it carries attributes the table declared.

```
 CORE (rust)                   BOUNDARY          HOST                      SENTRY
 ---------------------------   ---------------   -----------------------   ----------------
 warn!/info!  --> HostSinkLayer --> on_core_log --> logCoreLine          --> logs
  truapi.* or WARN+, capped,      (2 strings)      Timber / SwiftyBeaver     tag truapi.core
  unlisted target refused                          tag "truapi." + INFO+

 CoreEvent::emit --> HOST_SINK     --> on_core_event --> CoreEventLogger  --> logs + trail
  a marker plus the attributes it declared              HostLogSinkDestination

 a signal the host itself raised --> export_host_event --> HostMarkerReporter --> issues + trail
  the host calls into the core and is answered with the marker, its severity and
  those attributes the table declares, or with nothing, and then reports nothing

 an untargeted warn! or error! arrives under truapi.tracing.*, which the table
   keeps local, so it stops at the device log -----------------------------> (device only)
```

For a core line the table is the decision. `logCoreLine` logs a marker at the severity the table gives it, and a marker the table does not list at debug, and every core line carries the same `truapi.core` tag, so the host's own tag filter only passes what the table already chose. Every exported marker is raised as an event today, so what travels this route is local and reaches the device log alone.

## What this does not touch

The two tag filters stay, the one in `HostLogSinkTree` and the one in `HostLogSinkDestination` beside its info `minLevel`. No host writes a `truapi.` log line of its own today, so what they hold is a route rather than a set of callers: a line reaching the logger under that prefix by a way nobody planned is turned away there rather than sent.

Each tag sends at most 60 lines a minute, and each `truapi.core` marker 60 of its own, so one noisy tag or marker cannot hide the others. A core event counts against its marker, so a marker stuck in a loop costs at most 60 lines a minute per device and the first line of the next minute says how many it stood in for. That cap is on the log route alone. A host marker is a captured event, which `HostLogFilter` never sees, so nothing rate limits one on the way out, and what holds a repeat down is the collapse on the trail.

Both hosts count at the SDK's own gate, in `HostLogFilter`, which the SDK calls on every log whatever route reached the logger. A log carrying no tag this host writes is turned away there, so a line reaching the logger by a route nobody planned never leaves. The first line after a minute that dropped some carries the count as a `dropped` attribute rather than following an extra line, since emitting a log from inside the callback would re-enter it.

Android installs that gate in `SentryLogGate`, which starts the SDK itself so both it and the breadcrumb gate are in place before the first log, and reads every other option from the manifest as the SDK does when it starts itself. A build whose manifest carries no DSN starts nothing. iOS sets the same two callbacks where it starts the SDK, in `SentryIssueMonitoringService`.

A product's console output never reaches the sink. `ProductWebChromeClient` on Android and `JSEngineLogger` on iOS log it untagged at its own level. Only a testing build keeps it on the device, in the Android debug log or the iOS testnet log file, and a release build drops it. A product reports to its own Sentry project.

Telemetry leaves through eight senders, four on each host, one per thing Sentry stores: a captured event, a log, a gauge and a breadcrumb. iOS carries five protocols (`HostEventRecording`, `IssueReporting`, `HostBreadcrumbRecording`, `HostLogSink`, `DeviceReadingsMonitoring`), and `IssueReporting` reaches the backend through the recorder rather than through a sender of its own. On Android the four are `SentryEventCapture`, `SentryHostBreadcrumbRecorder`, `SentryHostLogSink` and `SentryMetricsCapture`, and both `HostLogSinkTree` and `CoreEventLogger` reach the log one through `HostLogSink`.

**The web host has no core-log channel at all.** `on_core_log` is declared on `HostCallbacks` in `native/callbacks.rs`, inside `truapi::native`, which `lib.rs` gates behind `#[cfg(not(target_arch = "wasm32"))]`. There is no `onCoreLog` in any TypeScript source, and `truapi-codegen` walks the `platform` modules, never `native`. So Desktop and dot.li receive no core diagnostics, under any design.

## Approach

The core owns a table of every marker it may address to a host, each saying whether it may leave the device and at what severity. What its detail may hold is the doc comment beside it, read by reviewers rather than by anything on a device. It exposes that table through a `#[uniffi::export]` function, the way `parse_product_id` in `native.rs` is already exposed, so it rides `uniffi-bindgen-cli` with every other binding and needs no new emitter and no new CI job. Each host reads it once at startup and matches a target exactly, instead of keeping a list of exported prefixes of its own.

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

A host marker is captured as an event and a core marker leaves as a log, and that split is the design rather than unfinished work. A host marker records one incident on one device and carries the shared origin group a query filters on, which is what an issue is for. A core marker records a rate rather than an incident, and capturing it would attach a host stack trace from whichever thread the core happened to call back on, which says nothing about what went wrong. Both hosts route the same way, so a marker lands in the same product whichever raised it, and the trail carries both. Alerting on a core marker is an alert rule on its name rather than a reason to capture it.

The table names five of them today, two for product notifications and three for product payments, and both hosts raise the same five. A booking that did not reach the system and the store together is an error, and one the host refused because it already had as many as it allows is a warning, so the two are separate entries rather than one entry at two levels. The cap counts every product's bookings together, on iOS those of every stack, so the refusal names which product was turned away and how many the host counted. Severity belongs to the marker rather than the caller, so a signal lands at one level on both hosts rather than at one each picks for itself.

The table lives in `truapi::markers`, beside the logging layer that enforces it rather than in `truapi::platform` with the host-facing contracts, because the predicate and the list have to stay together. The UniFFI surface over it sits in `truapi::native` with the rest of the exported functions.

The map is the lookup itself rather than a list a host has to index, so the bindings carry no mirror of the registry struct: only the enums cross, as `[String: MarkerClass]` in Swift and `Map<String, MarkerClass>` in Kotlin.

`CoreMarker` crosses with them. It is a name per entry, emitted from the same list that emits the constants, so a host names a marker rather than spelling its target. A host therefore cannot ask about a target the table does not hold, and a misspelling is a compile error in Swift and Kotlin rather than a report that never arrives.

The web hosts read the same table as `CORE_MARKERS`, a `ReadonlyMap<string, MarkerClass>` that `@parity/truapi-host/markers` exports. It is its own entry point so a package that decides what to forward depends on the table alone and not on the host runtime. `truapi-codegen` links against the registry and writes it out, so the UniFFI surface and the TypeScript one are two spellings of one list.

What an exported marker may carry is declared on its entry rather than left to prose, and a local one documents its attributes in its doc comment instead, since the builder holds only an exported marker to a declaration. The declaration does not cross to a device: it is read inside the core, by the event builder for the core's own facts and by `export_host_event` for a host's, so both are held to one list. The reasoning behind a declaration stays as the doc comment on the entry, for reviewers.

A set several markers share is declared once and named by each of them, which is what `HOST_ORIGIN` is. It holds which host a signal came from, the platform, the build of the app, its version, the system under it and which run of the app raised it, so a marker a host raises keeps the fields a query groups by without restating them. The two hosts do not hold the same set, so a field one has no equivalent of is absent from its signals rather than empty. Every key in it is text or a count rather than a label, because a label is a standing claim that the core wrote the value in its own source, and `export_host_event` reads an attribute's kind from the shape of the value a host handed it. The bound and the escaping each host string passes through is what stands in for that guarantee.

An unregistered target is caught three times over, in this order:

| Where | What happens |
|---|---|
| compile time | every call site names a table entry, a constant in the core and a `CoreMarker` on a host, so a misspelled marker does not build |
| `admits_host_marker` | a target the table does not list is refused on either way out of the core, a literal or a runtime-built one alike |
| host | a target absent from the table it read is treated as `Local` |

That predicate is what actually enforces it for a target built at runtime. The names make a typo a build failure rather than a silent drop, on both sides of the bindings. The host check backstops the map, which is keyed by target and so survives bindings older than the core. A name crosses as its position in the table, so the host event path relies on the bindings and the core being built together, which is what shipping them in one artifact gives it.

**What the table decides.** A marker absent from it is local, because lookup is exact. `MarkerClass::Export { severity }` is what keeps a core error an error at Sentry rather than flattening it to a warning. The rule exists once, in the core, whatever the host count.

The two tag filters stay. They gate a route rather than a set of callers, so a line arriving on a `truapi.` tag that nothing here planned is turned away by them. Deleting them would ship every host debug line on any tag.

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

Both apps send a marker the table exports to Sentry at the table's severity, as a log whose body is the marker, tagged `truapi.core`, with each attribute beside the tag, and put the same marker on the trail an issue carries. A marker the table keeps local or does not list never reaches Sentry and goes on no trail. On Android both bridges call one injected `CoreEventLogger`, which writes the event to the device log at debug and hands an exported marker to `HostLogSink`, bound to `SentryHostLogSink`, and to `HostBreadcrumbRecorder`. `HostLogSinkTree` forwards the lines it matches to that same sink, so Sentry logs there leave from one place. On iOS both bridges call `logCoreEvent` on the logger they already hold, typed `CoreEventLoggerProtocol`. It logs the event as a `[truapi.core]` line at the marker's level, or at debug when the marker is not exported, and carries the attributes as SwiftyBeaver context. `HostLogSinkDestination`, the one destination that holds the `HostLogSink`, forwards that line at info and above as the marker with the attributes as fields, and writes the crumb.

## The trail an issue carries

A crash arrives with a stack trace and nothing before it. A trail is the only thing the reporting backend attaches to one, so an exported marker goes on the trail as well as wherever else it lands, and an issue then says what the core and the host were doing rather than only where the process stopped.

**Only an exported marker is on it.** A gate on the SDK, `beforeBreadcrumb` on both hosts, admits one category, `truapi.marker`. The switches beside it are the saving rather than the rule: iOS clears `enableAutoBreadcrumbTracking` and `enableNetworkBreadcrumbs`, and Android calls `enableAllAutoBreadcrumbs(false)`, which reaches six of the SDK's flags and not the fragment, navigation or request ones. The gate is what holds, so a source those switches miss, or that someone turns back on later, trails nothing.

**A crumb carries what the marker's entry declares.** Its message is the marker, its level is the table's severity, and its data is the attributes the table returned, through the same conversion the event itself takes. Nothing else is added, so a trail holds no request URL, no screen name, no provider text and nothing a person typed.

**Four write points, two per host.** A core marker goes on the trail where it reaches the log sink, in `CoreEventLogger` on Android and `HostLogSinkDestination` on iOS. A host marker goes on it where the record comes back, in `RealHostEventCapture` on Android and `HostMarkerReporter` on iOS. iOS writes it on the thread that raised the marker, which is why `HostLogSinkDestination` sets `asynchronously = false`: the trail is read at the moment a crash is written, so a crumb queued behind the raising thread can miss its own crash.

**A repeat collapses.** `CollapsingHostBreadcrumbRecorder` wraps the real recorder on both hosts and drops a crumb matching the one before it on marker, level and attributes. Both routes share the one recorder, so they agree on which crumb was last. A marker carrying a value that changes, a counter or an ephemeral port, is not a repeat and is not collapsed, which is the point of matching on the attributes too: what collapses is a loop saying the same thing.

**A trail survives a native abort.** A crumb has to reach the scope a native crash is read from before the process goes, and it does, so an abort inside the core arrives carrying the markers raised before it. iOS writes that scope on the calling thread. Android hands it to the SDK's own executor, so the last marker before an abort can lose that race and the trail end one short.

**How long it is.** Both hosts keep the newest 100 and the SDK drops the oldest past that, so a trail is the recent past rather than the session, which is what a crash wants. The log gate's cap of 60 lines a minute does not reach here, because the crumb is written whether or not that gate keeps the line beside it, so a burst the gate trims still fills the trail. The collapse is what stands in for it, and for a core marker the count of how often something repeated stays on the log route, since a crumb cannot be amended once added.

## Trade-offs

The cost is that every new marker has to be registered, which the author cannot skip because an unregistered target does not compile. That is deliberate: it is the same friction that stops a marker shipping off-device without anyone saying what it carries.

A host has to call the function to hold the table at all, so a host that never calls it holds no policy. Carrying the class on the callback itself would make that impossible to miss, at the cost of a boundary signature every conformer and test double would follow. There is no per-host fallback underneath it, which is the real weakness here and worth stating.

The benefit is that the number of places the rule is written stays at one as hosts are added, and that a marker is local until someone states otherwise rather than exported until someone notices.

## Funding events

Funding's flow facts leave the core as core events under markers the table keeps on the device, so each app's `onCoreEvent` sink writes them to its own log at debug and they go no further. The exceptions are the faults, which are exported and reach Sentry through the gates the hosts already have. No host code is written for them beyond that sink.

**The markers.** Each fact is a `truapi.funding.*` entry in the `markers!` table, `Local`, except `truapi.funding.ended_unexpectedly`, which is `Export(Error)` so a fault can be alerted on. What the store keeps between runs, and what a provider answered that does not fit, sit under `truapi.funding_store.` and `truapi.funding_provider.` instead, because they carry no session and no reference. The table gates the event path as it does the log path, so a local entry reaches a host's own log and nothing beyond it, and an entry missing from the table reaches no host at all. Each entry documents the attributes it carries in its doc comment, and `ended_unexpectedly`, the one that is exported, declares them on the entry as well.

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

1. Do metrics want the same treatment that events have, or is a count on an event enough? Funding's measures are counts on its core events for now.
2. When Desktop and dot.li get a core-log channel, does it carry the class on each line or read the table the way the native hosts do?
3. Android hands the native crash scope to the SDK's own executor, so the last marker before an abort can lose that race. Whether that wants a synchronous scope sync, and what it would cost on the raising thread, is open.
4. A repeat collapses on the trail, so how many times something repeated survives on the log route for a core marker and nowhere at all for a host one. Whether a trail wants that count, which means amending a crumb the SDK has already taken, is open.

## Delivery

Both native hosts read the table and keep no list of their own. Desktop and dot.li read the same table once they have a core-log channel to carry it on, which is the work left. Tracked on #1796, and on #2330 for what reaches Sentry and by which route.
