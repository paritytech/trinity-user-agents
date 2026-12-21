import type { ExecutableKind, ProductId } from "@parity/truapi";
import type {
  HostChatActionSubscribeItem,
  HostRendererActionSubscribeItem,
  ProductRendererRenderRequest,
  RendererNode,
  WireProvider,
} from "@parity/truapi";
import { CoreStorageKey as GeneratedCoreStorageKey } from "./generated/host-callbacks.js";
import type { CoreAdmin, CoreStorageKey } from "./generated/host-callbacks.js";

// The typed capability interfaces below come straight from the
// `truapi::platform` Rust module via `truapi-codegen --platform-ts-output`.
// They are the host-author-facing surface: each method takes/returns
// typed wrappers (`HostDevicePermissionRequest`, etc.) rather than raw
// SCALE bytes. The web worker pairing-host runtime adapts this typed surface
// into the byte-oriented callback bridge consumed by the WASM core.
export * from "./generated/host-callbacks.js";
export type { JsonRpcConnection as PlatformJsonRpcConnection } from "./generated/host-callbacks.js";

/** Encode a typed core-storage slot for hosts that need an opaque backing key. */
export function encodeCoreStorageKey(key: CoreStorageKey): Uint8Array {
  return GeneratedCoreStorageKey.enc(key);
}

/**
 * Async-or-sync return. Synchronous hosts (e.g. the dotli main-thread
 * shell hitting localStorage) can return a plain value; the WASM bridge
 * awaits every return so an `async` impl also works.
 */
export type Awaitable<T> = T | Promise<T>;

/**
 * Open a JSON-RPC connection for `genesisHash`. The wasm bridge passes
 * `onResponse` so the host can push JSON-RPC replies back asynchronously.
 * Returning `null` (or throwing) tells the core no provider is available.
 */
export type ChainConnect = (
  genesisHash: string,
  onResponse: (json: string) => void,
) => Awaitable<ChainConnection | null>;

/**
 * Per-connection handle returned by `chainConnect`. `send` forwards a
 * SCALE-encoded JSON-RPC request; `close` tears the connection down.
 */
export interface ChainConnection {
  send(request: string): void;
  close(): void;
}

/**
 * Verbosity threshold for the wasm core's `tracing` output. The Rust core
 * parses the string; known values are `off`, `error`, `warn`, `info`, `debug`,
 * and `trace`.
 */
export type LogLevel = string;

/**
 * A test stack's policy on reserved values. The core reserves Polkadot's
 * genesis hashes and the `dot` TLD, and a policy can reserve more. A stack
 * that names a reserved value starts only when `allowed` is set. The core
 * refuses a policy it cannot read or that would reserve less than it says,
 * before it checks the stack. `ReservedValuesPolicy` in
 * `rust/crates/truapi/src/stack.rs` has the rules. A bundled stack's policy
 * is in its build config.
 */
export interface ReservedValuesPolicy {
  /**
   * Whether the stack may name reserved values. A build that sets it reserves
   * no extra values. Defaults to `false`.
   */
  allowed?: boolean;
  /**
   * Genesis hashes reserved on top of the core's, as hex or bytes. The `0x`
   * prefix is optional.
   */
  extraGenesisHashes?: (string | Uint8Array)[];
  /**
   * dotNS TLDs reserved on top of the core's, each written as a stack's TLD
   * is, without the leading dot. The core refuses an entry no stack can have:
   * one that is not a DNS label, or is `li` or `localhost`.
   */
  extraTlds?: string[];
}

/**
 * The Trinity stack a host runs: the bytes of its build config and of the
 * descriptor copy the config names, as the build ships them, and the link of
 * a stack the person imported, when they picked one. The core reads the
 * stack's link, the build's policy on reserved values and whether it accepts
 * imports from the config, and refuses a config it cannot read. `BuildConfig`
 * in `rust/crates/truapi/src/stack/build_config.rs` has the format.
 */
export interface BundledStack {
  /** The build config's bytes, a `*.build.json` file. */
  config: Uint8Array;
  /**
   * The bundled descriptor's bytes as served. When the config's link carries
   * a key, they are a signed envelope that verifies under it.
   */
  descriptor: Uint8Array;
  /**
   * The link of the stack the person imported, which the module's
   * `importStack` imported first, or absent to run the bundled stack. A link
   * to the build's own stack runs the bundled stack too. A runtime on an
   * imported stack opens the copy the import stored in its core storage, and
   * fails without one. Another stack's link is refused in a build whose
   * config does not set `imports`.
   */
  imported?: string;
}

/** What a host shows a person before it first runs a stack they imported. */
export interface StackImportPrompt {
  /**
   * The descriptor's `name`, whatever the stack calls itself, without control
   * characters, bidirectional overrides or zero width spaces and cut to 128
   * characters. Empty when nothing remains.
   */
  name: string;
  /** The link carries no key, so whoever serves the descriptor decides it. */
  unsigned: boolean;
  /**
   * The link or a URL the descriptor names, such as a chain RPC endpoint, a spec
   * file or a service, is `http` or `ws`, so it is reached without TLS. A
   * fork's source does not count, since it is another stack's descriptor.
   * Someone on the same network can then change what the URL serves, and for an
   * unsigned stack that includes the descriptor itself.
   */
  localUnencrypted: boolean;
  /**
   * The stack uses the TLD of the stack the build ships, so it sees the same
   * accounts.
   */
  sharesBundledTld: boolean;
}

/**
 * What `importStack` comes to: the build's own stack, which runs with no
 * prompt, or an imported stack that is stored and runs once the person confirms
 * `prompt`. Importing a stack again gives the same answer, so a host deletes the
 * storage of a declined stack only when the person never confirmed it before.
 */
export type StackImport =
  | { kind: "bundled" }
  | { kind: "imported"; prompt: StackImportPrompt };

/**
 * Why `importStack` rejected: what the host passed is refused, the link is not
 * a stack link, the build does not accept imports, the descriptor could not be
 * fetched, the stack cannot run, it is past its `expiresAt` and the core got no
 * renewed copy, the copy it fetched was not stored, or core storage could not
 * be read.
 */
export type StackImportErrorKind =
  | "invalid"
  | "invalidLink"
  | "importsNotAccepted"
  | "unreachable"
  | "refused"
  | "expired"
  | "notStored"
  | "storageUnavailable";

/** The `Error` `importStack` rejects with, its message starting `importStack:`. */
export interface StackImportError extends Error {
  kind: StackImportErrorKind;
}

/** What the host fetches: the stack's descriptor or its DUB's attester. */
export interface StackFetchRequest {
  /** The URL to fetch. Send a `GET` and do not follow redirects. */
  url: string;
  /** The `ETag` to send as `If-None-Match`, absent to fetch without one. */
  ifNoneMatch?: string;
  /**
   * The largest body the core takes. Stop reading once a body passes it: the
   * core refuses a longer body, so the rest only costs memory.
   */
  maxBytes: number;
}

/**
 * What the server answered to a `StackFetchRequest`. The core decides what it
 * serves: a `200` within `maxBytes` is the descriptor, a `304` counts only
 * for a request with `ifNoneMatch`, and a redirect or any other status is a
 * failed fetch.
 */
export interface StackFetchAnswer {
  /**
   * The HTTP status code. A browser's `fetch` with `redirect: "manual"`
   * reports a redirect as `0`, without its `Location`.
   */
  status: number;
  /** The response's `ETag`. */
  etag?: string;
  /** The response's `Location`, where a redirect leads. */
  location?: string;
  /**
   * The body of a `200`, up to where the host stopped reading. The core reads
   * no other answer's body.
   */
  body?: Uint8Array;
}

/**
 * A difference between the stack's descriptor and what one of its chains, or
 * its DUB, answered.
 */
export type StackMismatch =
  | {
      /**
       * The chain's last connection reached one with a different genesis
       * hash from the descriptor's, as happens after a chain restarts from
       * genesis. The core refused that connection.
       */
      kind: "genesisHash";
      /** The chain's role in the descriptor. */
      role: string;
      /** The genesis hash the descriptor names, as `0x` hex. */
      named: string;
      /** The genesis hash the chain gave, as `0x` hex. */
      answered: string;
    }
  | {
      /**
       * People's `NetworkSuffix` is not the descriptor's `tld`. The core
       * derives its identities under `peopl.<tld>` and builds proof contexts
       * with People's suffix, so an identity derived under one does not match
       * the other. The core keeps using People.
       *
       * A signing host reads the suffix during its allowance work and keeps it
       * in memory only. A runtime built again, after a relaunch or for
       * `restartRequired`, lists none until it reads the suffix itself.
       */
      kind: "networkSuffix";
      /** The descriptor's `tld`. */
      named: string;
      /**
       * The suffix People gave. Printable ASCII stays as it is, apart from a
       * backslash, single quote or double quote, which gets a backslash before
       * it. Any other byte is written as `\t`, `\r`, `\n` or `\xNN`.
       */
      answered: string;
    }
  | {
      /**
       * People holds no attestations for the DUB's attester, for example
       * after a People wipe, and refuses the usernames the DUB attests. Show
       * the DUB as out of service. Only a host with `fetchStackDescriptor`
       * checks the DUB, and a new runtime lists none until it has checked.
       */
      kind: "dubAttester";
      /** The DUB's base URL, as the descriptor names it. */
      dub: string;
      /** The account the DUB gave as its attester, as `0x` hex. */
      attester: string;
    };

/** The stack the core runs, and what the host shows and does about it. */
export interface StackStatus {
  /**
   * The verified descriptor the core runs, as plain descriptor JSON. The
   * host's own features read their chains and services from it. On a `stack`
   * allowed reserved values each chain's `lightSpec` is the bundled
   * descriptor's. It carries no signature, so a light client opens from the
   * served bytes of a copy instead. On a `stack` allowed reserved values that
   * is the bundled one. On any other stack the bundled copy names the chains
   * from before a wipe, and the core does not hand out the served bytes of a
   * copy it took: a host that follows a wipe on its light client runs its own
   * stack reader, such as `@parity/trinity-stack/reader`, and opens from the
   * copy it accepted.
   */
  descriptor: string;
  /**
   * The descriptor's `generation`, which changes when the stack restarts its
   * chains. An operator can leave it unchanged after a wipe that gave a chain a
   * new genesis hash, so store data cached for a chain, such as a light
   * client's database, under the generation and that chain's genesis hash: data
   * stored under another pair is for a chain that is gone.
   */
  generation: string;
  /**
   * Past `validUntil` when the core last looked, at start and after each
   * fetch: show the stack as stale and keep running on it.
   */
  stale: boolean;
  /**
   * Past `expiresAt` when the core last looked, at start and after each
   * fetch: the stack has shut down.
   */
  expired: boolean;
  /**
   * The core stored a newer copy that changes the genesis hash of the relay,
   * Asset Hub, People or Bulletin chain, the network, the generation, or a
   * service or contract a native host reads at launch. It runs that copy from
   * its next start, so build the runtime again to follow it. A copy that
   * changes a field the bundled descriptor pins, such as the TLD, never sets
   * it: the core refuses that copy.
   */
  restartRequired: boolean;
  /**
   * The last finished fetch. Not set before the first one. A fetch that
   * changed the stored record finishes once that record is stored or its
   * store fails; the whole status shows it only from then on.
   */
  lastRefresh?: {
    /**
     * `current`: the published descriptor is the copy the core holds.
     * `unreachable` and `refused`: the core keeps the copy it holds.
     * `notStored`: the published descriptor is newer, but core storage did
     * not keep it, so the core asks for no restart and stores it after the
     * next fetch.
     */
    outcome: "current" | "unreachable" | "refused" | "notStored";
    /**
     * Why a fetch was `unreachable` or `notStored`, or the rule a `refused`
     * descriptor breaks.
     */
    reason?: string;
  };
  /**
   * Where a chain's or the DUB's last answer differed from the descriptor the
   * core runs: its chains in the descriptor's order, then People's
   * `NetworkSuffix`, then the DUB's attester. The suffix and the attester are
   * listed only once this runtime has read them. While a chain or the DUB is
   * listed, a host with `fetchStackDescriptor` is asked for the descriptor
   * every five minutes instead of every hour, until a newer copy that names a
   * new genesis hash for every listed chain, and a new DUB if the DUB is
   * listed, waits for the next start, or the published copy changes a pinned
   * field, which only a new build takes. A light client answers from its own
   * chain spec, so it never lists a chain that restarted.
   */
  mismatches: StackMismatch[];
}

/**
 * Raw callbacks a host passes to the wasm runtime, next to the generated
 * ones, to keep the stack's descriptor current. Without
 * `fetchStackDescriptor` the core stays on the copy it started from.
 */
export interface StackCallbacks {
  /**
   * Send `request` as a `GET` with `redirect: "manual"` and answer with what
   * the server sent, whatever its status. The core fetches the stack's
   * descriptor and its DUB's attester this way. Throw or reject only when no
   * answer came, such as on a network error: the core keeps its copy and
   * reports `unreachable`, or asks the DUB again five minutes later. The core
   * gives up after 30 seconds. It asks for the descriptor once its copy is an
   * hour old, which is at start unless the copy it stored was fetched less
   * than an hour ago. A browser can read the DUB's answer only when the DUB
   * allows the page's origin through CORS.
   */
  fetchStackDescriptor?(
    request: StackFetchRequest,
  ): StackFetchAnswer | Promise<StackFetchAnswer>;
  /**
   * The stack's status when the runtime starts, and on each change. For a
   * host without `fetchStackDescriptor` only `mismatches` can change. A
   * runtime built from a test stack has no status and calls neither callback.
   */
  stackChanged?(status: StackStatus): void;
}

/** Configuration for one product runtime hosted by the wasm core. */
export interface ProductRuntimeConfig {
  /**
   * Stable identifier used to scope product accounts, permissions, and storage.
   * It is an id the host's stack serves. A pairing or signing host runtime's
   * `parseProductId` gives it for a name, such as one written under `dot` on
   * a stack with another TLD.
   */
  productId: ProductId;
  /** Defaults to `App`. Workers open their connection through a `WorkerAttempt`. */
  executionKind?: Exclude<ExecutableKind, "Worker">;
  /** Metadata describing the host application. */
  host: {
    /** Human-readable host name. */
    name: string;
    /** Host icon URL. */
    icon?: string;
    /** Host application version. */
    version?: string;
    /**
     * Platform category the host runs on, reported to products via
     * `System.host_info`. Hosts that omit it report `"Unknown"`.
     */
    platform?: "Web" | "Android" | "Ios" | "Desktop" | "Cli" | "Unknown";
  };
  /** Metadata describing the platform running the host. */
  platform?: {
    /** Platform or operating-system name. */
    type?: string;
    /** Platform or operating-system version. */
    version?: string;
  };
  /**
   * The stack the host build runs. Every chain the core uses, the network
   * `getChainInfo` reports and the TLD a signing host derives its identities
   * under come from it.
   */
  stack: BundledStack;
  /** Wallet pairing configuration. */
  pairing: {
    /** URI scheme used for wallet pairing deeplinks. */
    deeplinkScheme: string;
  };
}

/**
 * Sink for one render. `onUpdate` receives a complete replacement tree each
 * time; there is no patching.
 */
export interface RenderSink {
  onUpdate(node: RendererNode): void;
  /**
   * The render ended cleanly and the last tree delivered stands. Exactly one
   * of `onComplete` or `onError` fires per render.
   */
  onComplete?(): void;
  /**
   * The render failed and any tree already delivered is partial, so it must
   * not be left on screen as final. Covers a product that declined or could
   * not encode a tree, a connection that may not reach the renderer or has
   * closed, and a tree the host's own codec or renderer rejected.
   */
  onError?(error: Error): void;
}

/** Starts one product worker and returns its launch immediately. */
export interface WorkerEngine {
  start(attempt: WorkerAttempt): WorkerLaunch;
}

/** Owns the platform resources for one start, including startup work still in progress. */
export interface WorkerLaunch {
  stop(): void;
}

/** The product and connection for one start. */
export interface WorkerAttempt {
  readonly productId: ProductId;
  /** Open this attempt’s product channel once, while the attempt is current. */
  openExecution(): Promise<TrUApiProductProvider>;
  moduleStarted(): void;
  failed(reason: string): void;
}

export interface WorkerClaim {
  /** Returns the next ready execution, or undefined when the claim or host closes. */
  waitForExecution(): Promise<WorkerExecution | undefined>;
  release(): void;
}

/** Availability reported by the shared Rust manager. */
export type WorkerExecutionState =
  | { state: "idle" | "pending" }
  | { state: "running"; execution: WorkerExecution };

export interface TrUApiProductProvider extends WireProvider, CoreAdmin {
  /**
   * Re-tune the wasm core's log level at runtime. Present on runtimes that
   * keep a live channel to the core (e.g. the Web Worker provider); absent on
   * one-shot constructions that only accept `logLevel` up front.
   */
  setLogLevel?(level: LogLevel): void;
}

/** Operations on the worker execution published by the manager. */
export interface WorkerExecution {
  /**
   * Publish one host-authored Chat action into the product's action stream —
   * the path a posted message, a command, or a host-drawn `Actions` button
   * takes back to the product. Buffered until the product subscribes. Rejects
   * when this connection may not reach Chat.
   */
  publishChatAction(action: HostChatActionSubscribeItem): Promise<void>;

  /**
   * Publish one action triggered inside a product-rendered body. Buffered
   * until the product subscribes. Rejects when this connection may not reach
   * the product's renderer.
   */
  publishRendererAction(item: HostRendererActionSubscribeItem): Promise<void>;

  /**
   * Ask the product to draw one body, streaming replacement trees until the
   * returned disposer is called. Reports failure through `sink.onError` rather
   * than throwing, so a dead render never takes the host's surrounding surface
   * with it.
   */
  render(request: ProductRendererRenderRequest, sink: RenderSink): () => void;
}
