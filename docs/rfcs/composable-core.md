---
title: "Composable Core"
owner: "@johnthecat"
status: draft
---

# RFC — Composable Core

## Summary

A host builds the truapi core from parts. Each part the core needs from outside is an **extension point**: a trait in
`truapi`, beside the protocol types it names. A **provider** is a crate that implements one. A host takes a provider for
each extension point or implements it itself, and passes them all to one `HostRuntime` constructor, the same on every
platform. Between the core and a provider, a host can put code of its own.

Products are unchanged and still reach the core only through protocol frames.

Four changes to today's core get there, detailed under [Changes](#changes):

- The platform traits and `HostCallbacks` become extension points, exported to every host through UniFFI.
- The signing and pairing roles become two account holder providers under one non-generic `HostRuntime`.
- Chain access and the worker engine become extension points, with today's backends as providers.
- A web host composes npm packages, one per crate, whose TypeScript bindings UniFFI generates.

A [sketch](https://github.com/johnthecat/composable-core-sketch) implements the design on truapi's architecture, with
web, Swift and Kotlin hosts driving the core from a demo product.

## Motivation

A host's role is fixed when the core is built. The role is a type parameter of the core: a signing host runs
`HostRuntime<SigningHost>` and a pairing host `HostRuntime<PairingHost>`, each exported as a runtime of its own. Cargo
features pick which of them a WASM binary carries. So dotli's `wasm-signing-host` build, a dev version of the web host
that does not need pairing, is a binary of its own.

A host cannot put its own code around a part compiled into the core. Polkadot Web and Polkadot Desktop cannot show the
user the status of a request sent to the paired phone
([#1552](https://github.com/paritytech/trinity-user-agents/issues/1552)), because the core requests resource allocation
and ring VRF keys from the phone without involving the host. Even where the host approves an operation through a
callback, it cannot follow its progress or see its errors.

A host callback per case does not scale: each serves only some hosts, and the core has to foresee and maintain every
one.

## Approach

The design has four parts:

- [Layering](#layering): which crate holds what.
- [Extension points](#extension-points): what the core asks of a host, and the contract each call keeps.
- [Composition](#composition): how a host builds its runtime, natively and on the web.
- [Host code around a provider](#host-code-around-a-provider): how a host sees and extends what a provider does.

### Layering

`truapi` holds the protocol, the extension points and the core. Each provider is a crate of its own. An arrow points at
what a part depends on:

```mermaid
flowchart LR
    providers["<b>truapi-host-provider-*</b><br/>providers"]

    subgraph truapi["<b>truapi</b>"]
        direction LR
        core["the core<br/>runtime feature"]
        extension["the extension points"]
        protocol["the protocol"]
    end

    sdk["<b>product-sdk</b><br/>over @parity/truapi"]
    product["<b>product</b>"]

    providers -- implement --> extension
    core -- defines --> extension
    core -- serves --> protocol
    extension -- names --> protocol
    protocol ~~~ sdk
    sdk -- speaks --> protocol
    sdk ~~~ product
    product -- calls --> sdk
```

One adapter on each side speaks the protocol: [product-sdk](https://github.com/paritytech/product-sdk) on the product
side, over the `@parity/truapi` client `truapi-codegen` generates, and the core on the host side.

The extension points name protocol types where they carry protocol data, so the core passes those types through. They
build without the `runtime` feature, so a provider depends on `truapi` without linking the core.

The crates:

| Crate                         | Holds                                                                         |
| ----------------------------- | ----------------------------------------------------------------------------- |
| `truapi`                      | the protocol, the extension points, and the core behind its `runtime` feature |
| `truapi-macros`               | `#[wire_trait(id)]` and `#[wire(id)]`                                         |
| `truapi-host-provider-<name>` | one provider                                                                  |

### Extension points

An extension point is a trait for something the core needs from outside: a platform service, or a part that only some
hosts need. It is never a Cargo feature. Each is a module of `truapi`, such as `storage`, holding the trait and the
types it adds to the protocol's. The trait carries `#[uniffi::export(with_foreign)]`, so every host implements it in its
own language from generated bindings.

Product storage and user confirmation are required. An optional extension point is an `Option`, and a product call that
needs a missing one fails as `Unsupported`.

Every extension point keeps the same contract:

- It lives in `truapi` with every type it names. UniFFI's Kotlin bindings do not compile a foreign trait's async method
  whose error or return type comes from another crate
  ([uniffi-rs#2675](https://github.com/mozilla/uniffi-rs/issues/2675)).
- The core takes it as an `Arc<dyn Trait>`, so the core's exported types stay non-generic.
- A call is `async fn(&self, owned values) -> Result<T, E>`.
- No call stays pending to deliver changes. State the core follows has a plain read, and changes go to a listener the
  core hands over once through `fn set_<value>_listener(&self, Arc<dyn Listener>)`.
- `E` is the protocol error of the method the call serves, which the core passes to the product unchanged. Only where
  the protocol has no error to reuse does the extension point declare `<Trait>Error`.
- An error derives `uniffi::Error` and lists the declared failures and `Unknown { reason }`. Its
  `From<uniffi::UnexpectedUniFFICallbackError>` turns anything else a foreign implementation throws into `Unknown`.
- The core calls it from one shared executor thread natively, and from the worker's thread on the web. So an async
  method suspends rather than blocks, and a sync method returns at once.
- An implementation never waits on the core inside a call the core made.
- Dropping a product runtime drops its calls in flight. A Swift or Kotlin task is cancelled, and a TypeScript
  implementation's `AbortSignal` aborts. If it ignores the signal, the core discards its result.

### Composition

Every host builds the core the same way: one `HostRuntime`, with each extension point it supplies as an argument.
`HostRuntime::new` is a UniFFI constructor that every platform calls alike. For each product it frames, the host then
passes a `ProductContext` and a `FrameSink`, which receives the product's frames.

A host with several roles links the provider of each and picks one when it builds its `HostRuntime`, so one build serves
every role.

Each crate is its own UniFFI namespace, and a host brings them together one of two ways:

- **Native**: the host's own crate links the core and its providers into one library. Swift compiles the bindings into
  one module, and Kotlin gets a package per crate.
- **Web**: the core and each provider are npm packages, each with its own WASM module and TypeScript bindings generated
  by uniffi-bindgen-react-native. `@parity/truapi-host` exports the core and the extension points. The host composes the
  packages in TypeScript, with no Rust toolchain.

On the web the core runs in a Web Worker, so the host composes the packages inside the worker. An extension point that
needs the page, such as user confirmation, forwards each call to the page over a message channel, aborts included. The
sketch composes on the page's thread instead.

The core and its provider packages release together from this repository. Each provider package names the exact
`@parity/truapi-host` version it was built against as a peer dependency, so a mismatched pair fails at install rather
than at a call. A provider from outside this repository builds against the same `truapi` version.

### Host code around a provider

A host can put its own code between the core and a provider. That code implements the extension point and forwards to
the provider, so it sees every call. It can add UI and state of its own, and make calls of its own. To follow pushed
changes, it gives the provider its own listener and forwards to the core's.

So code around the [remote account holder](#account-holder) can show the status of each request sent to the phone, with
no status API in the core. `host-container` and `host-papp`, which `@parity/truapi-host` replaced, composed a host the
same way.

## Example

An imaginary extension point, `Notifier`, is followed from its declaration to the hosts that use it.

`truapi` declares the trait, which fails with the protocol's error:

```rust
// "truapi" crate, "src/notifier.rs"

//! The `Notifier` extension point: notices shown to the user.

use crate::latest::HostPushNotificationError;

/// Shows a notice to the user.
#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait Notifier: Send + Sync {
	/// Shows `text` and resolves once the notice is on screen.
	async fn notify(&self, text: String) -> Result<(), HostPushNotificationError>;
}
```

The protocol error derives `uniffi::Error`, and turns anything else a foreign implementation throws into `Unknown`:

```rust
// "truapi" crate

impl From<uniffi::UnexpectedUniFFICallbackError> for HostPushNotificationError {
	fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
		Self::Unknown { reason: error.reason }
	}
}
```

The core takes the notifier in its constructor:

```rust
// "truapi" crate, behind the "runtime" feature

use std::sync::Arc;

use crate::{
	ProductRuntime,
	confirmation::UserConfirmation,
	notifier::Notifier,
	product::{FrameSink, ProductContext},
	storage::ProductStorage,
};

/// The host runtime: built once over the host's extension points, then shared by every product.
#[derive(uniffi::Object)]
pub struct HostRuntime {
	product_storage: Arc<dyn ProductStorage>,
	user_confirmation: Arc<dyn UserConfirmation>,
	notifier: Option<Arc<dyn Notifier>>,
}

#[uniffi::export]
impl HostRuntime {
	/// A runtime over the host's extension points. Without a notifier, notices fail as `Unsupported`.
	#[uniffi::constructor]
	pub fn new(
		product_storage: Arc<dyn ProductStorage>,
		user_confirmation: Arc<dyn UserConfirmation>,
		notifier: Option<Arc<dyn Notifier>>,
	) -> Arc<Self> {
		Arc::new(Self { product_storage, user_confirmation, notifier })
	}

	/// A runtime serving `product`, which sends its frames to `sink`.
	pub fn product_runtime(
		self: Arc<Self>,
		product: ProductContext,
		sink: Arc<dyn FrameSink>,
	) -> Arc<ProductRuntime> {
		Arc::new(ProductRuntime::new(self, product, sink))
	}
}
```

It serves `Notifications::send_push_notification` through `Notifier::notify`, and passes its error to the product
unchanged.

The provider depends on `truapi` without its `runtime` feature and exports its implementation to every host. A provider
with controls of its own exports an object instead, as the sketch's `MockPhone` does:

```rust
// "truapi-host-provider-notifier-log" crate, "src/lib.rs"

use std::sync::Arc;

use truapi::{latest::HostPushNotificationError, notifier::Notifier};

uniffi::setup_scaffolding!();

/// The log notifier, for a host to pass to the core or wrap.
#[uniffi::export]
pub fn log_notifier() -> Arc<dyn Notifier> {
	Arc::new(LogNotifier)
}

/// Notifier that writes each notice to the log.
pub struct LogNotifier;

#[async_trait::async_trait]
impl Notifier for LogNotifier {
	async fn notify(&self, text: String) -> Result<(), HostPushNotificationError> {
		tracing::info!("notice: {text}");
		Ok(())
	}
}
```

A native host's crate only links the crates it uses, with `use truapi as _;` and the same for each provider, since each
exports its own API. Each host then wraps the provider to show the notice in its own UI.

A web host does it in its worker, showing each notice through `page`, its message channel to the page. The generated
`Notifier` interface gives each method an optional `{ signal: AbortSignal }` last:

```ts
import { logNotifier } from "@parity/truapi-host-provider-notifier-log";
import { HostRuntime, type Notifier } from "@parity/truapi-host";

const inner = logNotifier();
const notifier: Notifier = {
  async notify(text, options) {
    await page.showNotice(text, options);
    await inner.notify(text, options);
  },
};
const runtime = new HostRuntime(productStorage, userConfirmation, notifier);
```

The iOS host does the same in Swift:

```swift
import HostCore

final class StatusNotifier: Notifier {
    private let inner: Notifier

    init(inner: Notifier) {
        self.inner = inner
    }

    func notify(text: String) async throws {
        StatusBar.shared.show(text)
        try await inner.notify(text: text)
    }
}

let runtime = HostRuntime(
    productStorage: productStorage,
    userConfirmation: userConfirmation,
    notifier: StatusNotifier(inner: logNotifier())
)
```

And the Android host in Kotlin, importing each crate's package:

```kotlin
import uniffi.truapi.HostRuntime
import uniffi.truapi.Notifier
import uniffi.truapi_host_provider_notifier_log.logNotifier

class StatusNotifier(private val inner: Notifier) : Notifier {
    override suspend fun notify(text: String) {
        statusBar.show(text)
        inner.notify(text)
    }
}

val runtime = HostRuntime(productStorage, userConfirmation, StatusNotifier(logNotifier()))
```

## Changes

What exists today, and what it becomes:

| Part                | Today                                                          | With the composable core                               |
| ------------------- | -------------------------------------------------------------- | ------------------------------------------------------ |
| Host role           | `HostRuntime<SigningHost>` or `HostRuntime<PairingHost>`       | One `HostRuntime` over an account holder provider      |
| Role of a web build | A Cargo feature such as `wasm-signing-host`, a binary per role | The provider packages the host installs, in one build  |
| Platform services   | Syscall traits in the `platform` module, such as `Navigation`  | One extension point per trait, exported through UniFFI |
| Native host surface | `NativeTrUApiHostRuntime` over the `HostCallbacks` trait       | `HostRuntime::new` over the extension points           |
| Web host surface    | Factories such as `createWebWorkerPairingHostRuntime`          | The same `HostRuntime::new`, in TypeScript             |
| Web bindings        | A bridge that `truapi-codegen` generates                       | Bindings that UniFFI generates                         |
| Web packaging       | One WASM binary in `@parity/truapi-host`                       | An npm package per crate, each with its WASM module    |
| Chain access        | RPC and light client backends inside `truapi-provider`         | `ChainProvider` as an extension point, a provider each |
| Workers             | A `WorkerEngine` the host implements                           | `WorkerEngine` as an extension point, with providers   |

The rest of the runtime, such as the stack and chain modules, stays unchanged behind the `runtime` feature. The product
side stays as it is too.

Two of these changes move real code between crates.

### Account holder

Today a signing host holds the user's accounts itself, and a pairing host reaches them on the paired phone over SSO.
Each is a role the core is built for.

With the account holder split, that is the only difference between the two. Both run one `HostAccounts` over an
`Arc<dyn AccountHolder>`, which is the wallet itself or a proxy to the phone's wallet. `AccountHolder` and `HostSession`
become extension points. `AccountHolder` follows the sketch's `Wallet`: a plain read of the accounts, and a listener for
their changes.

The code moves as follows:

- The core keeps `HostAccounts` and `ProductConsent`, with grant storage.
- Each side's implementations move into a provider crate, with the services only that side uses.
- The SSO wire protocol moves into its own crate, which both providers use.

The two providers:

| Provider              | Carries                                                                                                        | Linked by                    |
| --------------------- | -------------------------------------------------------------------------------------------------------------- | ---------------------------- |
| Wallet account holder | `WalletAccountHolder`, its `HostSession`, the SSO responder and per-peer services, statement allowance renewal | iOS, Android, CLI, test host |
| Remote account holder | `RemoteAccountHolder`, its `HostSession` over the paired phone and the SSO request service                     | Desktop, Web, CLI, test host |

### Worker engine

A product's worker runs product code in a sandbox, which each platform provides differently. Under
[core-owned worker management](https://github.com/paritytech/trinity-user-agents/pull/2512), the core keeps the
`WorkerManager`, which decides when each worker starts and stops. It has no sandbox: it runs worker code through a
`WorkerEngine`.

Today the mobile hosts implement `WorkerEngine` over WebViews, and dotli runs QuickJS in a Web Worker of its own.

`WorkerEngine` becomes an extension point, and the QuickJS engine its first provider. A native host links it into its
library. A web host loads its npm package in a Web Worker. A host with its own sandbox, such as a WebView, implements
`WorkerEngine` itself. Without a worker engine, a host runs no workers, and calls that need one fail as `Unsupported`.

## Trade-offs

- Changing an extension point changes every provider. CI builds the core and each provider separately, and each host
  tests its own combination.
- Every host's bindings carry the protocol types the extension points name.
- A native host needs the Rust toolchain to build its library.
- Each web module links UniFFI and the shared crates again: the sketch's four modules come to about 690 KB, against
  about 310 KB as one binary. Part of it is avoidable: a crate's UniFFI exports sit behind an opt-in Cargo feature,
  which a module that uses the crate only for its Rust types leaves off, as the sketch's product SDK does with
  `truapi`'s.
- On the web, a host implementation in the page answers each call over a message channel to the worker.
- uniffi-bindgen-react-native pins the workspace to UniFFI 0.31. Building a package needs the `wasm-bindgen` CLI, since
  the core reaches browser timers through it. The build patches the generated TypeScript in two places, so that objects
  pass between modules and inside an `Option`.
- A Swift wrapper cannot cancel the provider call it makes. UniFFI's Swift bindings do not drop a Rust future when the
  task awaiting it is cancelled ([uniffi-rs#3007](https://github.com/mozilla/uniffi-rs/pull/3007)), so the provider runs
  until it finishes. Kotlin cancels it, and so does TypeScript when the wrapper passes its `AbortSignal` on.

### Alternatives not taken

- A core generic over its providers. UniFFI does not export generic types.
- One WASM binary per web host, built from a crate of its own. Every web host would need the Rust toolchain.
- Extension points with types of their own in a crate of their own. They would mirror each protocol type they carry,
  with a conversion in the core, as `truapi-server` and `truapi-platform` did before
  [#1005](https://github.com/paritytech/trinity-user-agents/pull/1005).
- `#[extension_point]` and `#[extension_error]` macros. They would only wrap the UniFFI attributes and the `From` impl.

## Open questions

- Whether to release a prebuilt library for each standard native host, so a host with no providers of its own skips the
  Rust toolchain.
- Whether the web packages can share one WASM module for their common crates, to recover the size of one binary.
