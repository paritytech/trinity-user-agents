---
title: "Composable Core"
owner: "@johnthecat"
status: draft
---

# RFC — Composable Core

## Summary

Everything a host supplies to the truapi core becomes an extension point: a trait the core defines in a crate of its
own, with types of its own. A provider crate implements an extension point, and a host may implement one itself or use
an existing one. The host passes its choices to the `HostRuntime` constructor, which UniFFI exports to every platform.
This replaces `HostCallbacks` and the Cargo features that select a host role, such as `wasm-signing-host`. Products are
unchanged: they reach the core only through protocol frames.

A [sketch](https://github.com/johnthecat/composable-core-sketch) implements the design on truapi's architecture, with
web, Swift and Kotlin hosts driving the core from a demo product.

## Motivation

The `truapi` crate varies its builds with Cargo features, one build per host role. A host that runs in more than one
role, such as a remote host with a debug signing mode, ships one core build per role, each repeating the shared code. A
host may also need a platform-specific layer to manage its workers, and the
[core-owned worker lifecycle](https://github.com/paritytech/trinity-user-agents/pull/1278) leaves no place for it.

A host also cannot put its own code around a part compiled into the core. Polkadot Web and Polkadot Desktop cannot show
the user the status of a request sent to the paired phone
([#1552](https://github.com/paritytech/trinity-user-agents/issues/1552)), because the core requests resource allocation
and ring VRF keys from the phone without involving the host. Even where the host approves an operation through a
callback, it cannot follow its progress or see its errors.

A host callback per case does not scale: each serves only some hosts, and the core has to foresee and maintain every
one. With extension points, the host puts whatever code it needs between the core and a provider.

## Approach

### Layering

An arrow points at what a crate depends on:

```mermaid
flowchart LR
    product["<b>product</b>"]
    sdk["<b>product-sdk</b><br/>over @parity/truapi"]
    protocol["<b>truapi</b><br/>the protocol"]

    subgraph runtime["the runtime"]
        core["<b>truapi-host-runtime</b><br/>the core"]
        extension["<b>truapi-host-extension</b><br/>the extension points<br/>the core defines"]
    end

    providers["<b>truapi-host-provider-*</b><br/>providers"]

    product --> sdk
    sdk --> protocol
    core --> protocol
    core --> extension
    providers --> extension
```

The protocol is `truapi`'s, and one adapter on each side speaks it. On the product side that is
[product-sdk](https://github.com/paritytech/product-sdk), over the `@parity/truapi` client `truapi-codegen` generates.
On the host side it is the core, which alone translates between protocol payloads and extension point types. The
extension points sit in `truapi-host-extension`, which depends on neither the core nor the protocol, so a provider
depends on that crate alone. A host composes the core with providers and code of its own.

The crates:

| Crate                          | Holds                                                                         |
| ------------------------------ | ----------------------------------------------------------------------------- |
| `truapi`                       | the protocol: services with their wire ids and payloads, and the frame layout |
| `truapi-macros`                | `#[wire_trait(id)]` and `#[wire(id)]`                                         |
| `truapi-host-runtime`          | the core, moved out of `truapi`'s `runtime` feature                           |
| `truapi-host-extension`        | the extension points, one module each                                         |
| `truapi-host-extension-macros` | `#[extension_point]` and `#[extension_error]`                                 |
| `truapi-host-provider-<name>`  | one provider                                                                  |

The sketch names them without the `truapi-` prefix, with `protocol` and `protocol-macros` for the first two. The
protocol has no UniFFI export, so no host gets bindings for it.

### Today's runtime

These become extension points in `truapi-host-extension`, with types of their own:

- the syscall traits of `truapi`'s `platform` module, such as `ProductStorage` and `Navigation`, and the `HostCallbacks`
  native hosts implement;
- the chain access traits of `truapi-provider`, whose RPC and light client backends become providers;
- the account holder and the worker runtime, as in the [examples](#examples).

The rest of the runtime, such as the stack, chain and durable transaction modules, moves into `truapi-host-runtime`
unchanged. A native host that names protocol types through its bindings, in `HostBridge` and its callbacks, names
extension point types instead.

### Extension points

A core feature that only some hosts need, or that depends on the platform, is an extension point, never a Cargo feature.
Each is a module of `truapi-host-extension`, such as `storage`, holding the trait and the types it names, its error
among them. `#[extension_point]` adds the trait's UniFFI foreign-trait export, so every host implements it in its own
language from generated bindings.

Product storage and user confirmation are required. An optional extension point is an `Option`, and a product call that
needs a missing one fails as `Unsupported`. For each product it frames, the host also passes a `ProductContext` and a
`FrameSink`, which receives the product's frames.

An extension point names only its own crate's types. The core takes each as an `Arc<dyn Trait>`, so its exported types
stay non-generic.

A call is `async fn(&self, owned values) -> Result<T, <Trait>Error>`. No call stays pending to deliver changes: state
the core follows has a plain read, and changes go to a listener the core hands over once through
`fn set_<value>_listener(&self, Arc<dyn Listener>)`.

`<Trait>Error` lists only the declared failures. `#[extension_error]` adds `Unknown { reason }`, which anything else a
foreign implementation throws becomes. An error lives in its trait's crate, because UniFFI's Kotlin bindings cannot
lower another crate's error from a foreign trait's async method.

Natively the core calls every extension point from one shared executor thread, and on the web from the worker's thread.
So an implementation suspends rather than blocks, and a sync method, a listener's included, returns at once. No
implementation waits on the core inside a call the core made. Dropping a product runtime drops its calls in flight: a
Swift or Kotlin task is cancelled, and a TypeScript implementation's `AbortSignal` aborts. If it ignores the signal, the
core discards its result.

### Composition

Every host builds the core the same way: one `HostRuntime`, with each extension point it supplies as an argument.
`HostRuntime::new` is a UniFFI constructor that Swift, Kotlin and TypeScript call alike. It replaces
`NativeTrUApiHostRuntime` over `HostCallbacks` on native hosts, and role-specific factories such as
`createWebWorkerPairingHostRuntime` on the web.

Each crate is its own UniFFI namespace, composed one of two ways:

- **Native**: the host's own crate links the core and its providers into one library. Swift compiles the bindings into
  one module, and Kotlin gets a package per crate.
- **Web**: the core and each provider are npm packages, each with its own WASM module and TypeScript bindings generated
  by uniffi-bindgen-react-native. `@parity/truapi-host` exports the core and the extension points. The host composes the
  packages in TypeScript, with no Rust toolchain.

A host with several roles links the provider of each and picks one when it builds its `HostRuntime`, so one build serves
every role.

On the web the core runs in a Web Worker, as `@parity/truapi-host/web` runs it today, and the host composes the packages
inside the worker. An extension point that needs the page, such as user confirmation, is implemented in the worker by
code that forwards each call to the page over a message channel, and forwards an aborted signal too. The sketch composes
on the page's thread, which needs no forwarding.

The core and its provider packages release together from this repository. Each provider package names the exact
`@parity/truapi-host` version it was built against as a peer dependency, so a mismatched pair fails at install rather
than at a call. A provider from outside this repository builds against the same `truapi-host-extension` version.

Host code between the core and a provider implements the extension point and forwards to the provider, so it sees every
call. It can add its own UI and state, and make calls of its own. To follow pushed changes, it gives the provider its
own listener and forwards to the core's. So code around the [remote account holder](#account-holder) can show the status
of each request sent to the phone, with no status API in the core. `host-container` and `host-papp`, which
`@parity/truapi-host` replaced, composed a host the same way.

## Proposed solution

An imaginary extension point, `Notifier`, followed through each crate and host.

`truapi-host-extension` declares the trait and its error:

```rust
// "truapi-host-extension" crate, "src/notifier.rs"

//! The `Notifier` extension point: notices shown to the user.

use truapi_host_extension_macros::{extension_error, extension_point};

/// Why a notice was not shown.
#[extension_error]
pub enum NotifierError {
	/// The platform or the host refused to show it.
	#[error("refused: {reason}")]
	Rejected {
		/// Human-readable reason.
		reason: String,
	},
}

/// Shows a notice to the user.
#[extension_point]
pub trait Notifier: Send + Sync {
	/// Shows `text` and resolves once the notice is on screen.
	async fn notify(&self, text: String) -> Result<(), NotifierError>;
}
```

The core takes the notifier in its constructor:

```rust
// "truapi-host-runtime" crate, "src/lib.rs"

use std::sync::Arc;

use truapi_host_extension::{
	confirmation::UserConfirmation,
	notifier::Notifier,
	product::{FrameSink, ProductContext},
	storage::ProductStorage,
};

use crate::ProductRuntime;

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

It serves `Notifications::send_push_notification` through `Notifier::notify`, and maps `NotifierError` to the protocol's
`HostPushNotificationError`.

The provider depends only on `truapi-host-extension` and exports the implementation to every host. A provider with
controls of its own exports an object instead, as the sketch's `MockPhone` does.

```rust
// "truapi-host-provider-notifier-log" crate, "src/lib.rs"

use std::sync::Arc;

use truapi_host_extension::notifier::{Notifier, NotifierError};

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
	async fn notify(&self, text: String) -> Result<(), NotifierError> {
		tracing::info!("notice: {text}");
		Ok(())
	}
}
```

A native host's crate only links the crates it uses, with `use truapi_host_runtime as _;` and the same for each
provider, since each exports its own API.

A web host's worker imports the packages, wraps the provider and builds the runtime. The wrapper shows each notice
through `page`, the host's message channel to the page. The generated `Notifier` interface gives each method an optional
`{ signal: AbortSignal }` last:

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
import uniffi.truapi_host_extension.Notifier
import uniffi.truapi_host_provider_notifier_log.logNotifier
import uniffi.truapi_host_runtime.HostRuntime

class StatusNotifier(private val inner: Notifier) : Notifier {
    override suspend fun notify(text: String) {
        statusBar.show(text)
        inner.notify(text)
    }
}

val runtime = HostRuntime(productStorage, userConfirmation, StatusNotifier(logNotifier()))
```

## Trade-offs

- Changing an extension point changes every provider. CI builds the core and each provider separately, and each host
  tests its own combination.
- A native host needs the Rust toolchain to build its library.
- Each web module links UniFFI and the shared crates again: the sketch's four modules come to about 730 KB, against
  about 310 KB as one binary.
- uniffi-bindgen-react-native pins the workspace to UniFFI 0.31. Building a package needs the `wasm-bindgen` CLI, since
  the core reaches browser timers through it. The build patches the generated TypeScript in two places, so that objects
  pass between modules and inside an `Option`.
- Dropped: a core generic over its providers, since UniFFI does not export generic types.
- An extension point type that carries protocol data mirrors a protocol type, and the core translates between them. A
  protocol change that reaches the host changes both. Native bindings expose extension point types, not canonical
  protocol types.
- On the web, a host implementation in the page answers each call over a message channel to the worker.
- Dropped: one WASM binary per web host, built from a crate of its own, since every web host would need the Rust
  toolchain.
- Dropped: extension points naming protocol types, which would expose the protocol to providers and to every host's
  bindings.

## Open questions

- Whether to release a prebuilt library for each standard native host, so a host with no providers of its own skips the
  Rust toolchain.
- Whether the web packages can share one WASM module for their common crates, to recover the size of one binary.

## Out of scope

The product side: products, `@parity/truapi` and product-sdk stay as they are.

## Examples

### Account holder

The account holder split leaves the account holder as the only difference between a signing host and a remote host. Both
run one `HostAccounts<H>`, where `H` is the wallet itself or a proxy to the phone's wallet over SSO. `AccountHolder` and
`HostSession` then become extension points, and each side's implementations move into a provider crate with the services
only that side uses. The core keeps `HostAccounts` and `ProductConsent`, with grant storage. The SSO wire protocol moves
into its own crate, which both providers use. `AccountHolder` follows the sketch's `Wallet`: a plain read of the
accounts, and a listener for their changes.

| Provider              | Carries                                                                                                        | Linked by                    |
| --------------------- | -------------------------------------------------------------------------------------------------------------- | ---------------------------- |
| Wallet account holder | `WalletAccountHolder`, its `HostSession`, the SSO responder and per-peer services, statement allowance renewal | iOS, Android, CLI, test host |
| Remote account holder | `RemoteAccountHolder`, its `HostSession` over the paired phone and the SSO request service                     | Desktop, Web, CLI, test host |

### Worker runtime

The core keeps the worker manager, which counts the references held to each worker and serves the calls a worker makes
into the core. It also keeps each worker's stored state and applies its bundle updates. The core has no sandbox: it runs
worker code through `WorkerRuntime`, which starts a worker from a bundle with a channel to the core, and stops it.

The QuickJS runtime is the first provider. A native host links it into its library. A JS host, such as Polkadot Web,
loads its npm package in a Web Worker and carries the channel in its own TypeScript `WorkerRuntime`. A host with its own
sandbox implements `WorkerRuntime` itself. Without a worker runtime, a host runs no workers, and calls that need one
fail as unavailable.
