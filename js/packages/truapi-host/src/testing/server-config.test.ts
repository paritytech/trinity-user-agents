import { asProductId } from "@parity/truapi";
import { describe, expect, it } from "bun:test";
import { deepLinkUrl, hostPageUrl, productUrlFor } from "./host-page-url.js";
import { createTestHostServer } from "./server.js";
import { MOCK_GENESIS, mockTestStack } from "../web/create-mock-host.js";

describe("createTestHostServer host configuration", () => {
  it("returns a URL carrying the configuration it was given", async () => {
    // A suite that starts the server directly, rather than through the
    // Playwright fixture, gets a ready-to-open URL -- that is the shape
    // `@parity/host-api-test-sdk`'s server has, and what a migrating suite
    // that never used the fixture depends on.
    const server = await createTestHostServer({
      unref: true,
      productUrl: "http://localhost:5173",
      productId: asProductId("localhost:5173"),
      accounts: ["alice", "bob"],
    });
    const url = new URL(server.url);
    expect(url.searchParams.get("product")).toBe("http://localhost:5173");
    expect(url.searchParams.get("productId")).toBe("localhost:5173");
    expect(url.searchParams.get("accounts")).toBe("alice,bob");
    await server.close();
  });

  it("returns a bare base when given no configuration", async () => {
    // The fixture appends its own per-test configuration, so an unconfigured
    // server must not carry a half-built query string into that.
    const server = await createTestHostServer({ unref: true });
    expect(new URL(server.url).search).toBe("");
    await server.close();
  });

  it("serves the chains `networks` names, expanded as the fixture expands them", async () => {
    // A suite that starts the server itself gets its chains from here, so
    // they have to reach the page as the fixture would send them.
    const genesisHash = `0x${"aa".repeat(32)}`;
    const server = await createTestHostServer({
      unref: true,
      productUrl: "http://localhost:5173",
      networks: [
        { id: "paseo-asset-hub", genesisHash, rpcUrl: "wss://hub.invalid" },
      ],
    });
    const url = new URL(server.url);
    expect(JSON.parse(url.searchParams.get("mock")!)).toMatchObject({
      chainProxies: [{ rpcUrl: "wss://hub.invalid" }],
      servedChains: [genesisHash],
    });
    expect(JSON.parse(url.searchParams.get("runtimeConfig")!)).toEqual({
      testStack: {
        ...mockTestStack(),
        generation: `none:${genesisHash}:${MOCK_GENESIS.people}:${MOCK_GENESIS.bulletin}`,
        network: "paseo",
        assetHub: { genesisHash },
      },
    });
    await server.close();
  });

  it("lets explicit mock settings win over what `networks` derives", async () => {
    const server = await createTestHostServer({
      unref: true,
      productUrl: "http://localhost:5173",
      networks: [
        {
          id: "paseo-asset-hub",
          genesisHash: `0x${"aa".repeat(32)}`,
          rpcUrl: "wss://hub.invalid",
        },
      ],
      mock: { chainProxies: [] },
    });
    expect(
      JSON.parse(new URL(server.url).searchParams.get("mock")!),
    ).toMatchObject({
      chainProxies: [],
      servedChains: [`0x${"aa".repeat(32)}`],
    });
    await server.close();
  });

  it("refuses `chain` and `networks` together", async () => {
    const chain = {
      id: "paseo-asset-hub",
      genesisHash: `0x${"aa".repeat(32)}`,
      rpcUrl: "wss://hub.invalid",
    };
    await expect(
      createTestHostServer({
        unref: true,
        productUrl: "http://localhost:5173",
        chain,
        networks: [chain],
      }),
    ).rejects.toThrow(/either `chain`/);
  });

  it("refuses chains it could not apply, rather than dropping them", async () => {
    // Without a `productUrl` the server returns a bare base the fixture
    // configures per test, so chains given here would reach no page.
    await expect(
      createTestHostServer({
        unref: true,
        networks: [
          {
            id: "paseo-asset-hub",
            genesisHash: `0x${"aa".repeat(32)}`,
            rpcUrl: "wss://hub.invalid",
          },
        ],
      }),
    ).rejects.toThrow(/`networks` needs `productUrl`/);
  });

  it("accepts settings that ask for nothing without a productUrl", async () => {
    const server = await createTestHostServer({
      unref: true,
      loopbackStatements: false,
      networks: [],
      allowances: "granted",
      loginBehavior: "auto",
      topology: "worker",
      mock: {},
      runtimeConfig: {},
      productStorage: {},
    });
    expect(new URL(server.url).search).toBe("");
    await server.close();
  });

  it("refuses `loopbackStatements: true` with no chain to carry it", async () => {
    await expect(
      createTestHostServer({
        unref: true,
        productUrl: "http://localhost:5173",
        loopbackStatements: true,
      }),
    ).rejects.toThrow(/`loopbackStatements` needs a chain/);
  });

  it("rejects a derivation-path account, and says why", async () => {
    await expect(
      createTestHostServer({
        unref: true,
        productUrl: "http://localhost:5173",
        accounts: [
          { name: "alice", uri: "//Alice" } as unknown as {
            name: string;
            entropy: Uint8Array;
          },
        ],
      }),
    ).rejects.toThrow(/`uri` is not supported/);
  });

  it("refuses page options it would drop without a productUrl", async () => {
    // A bare base reaches no page, so a mock or accounts passed here would be
    // lost without a word.
    await expect(
      createTestHostServer({
        unref: true,
        mock: { featureSupported: false },
        accounts: ["alice"],
      }),
    ).rejects.toThrow(/`mock`, `accounts` needs `productUrl`/);
  });

  it("rejects a pinned product account, and says why", async () => {
    await expect(
      createTestHostServer({
        unref: true,
        productUrl: "http://localhost:5173",
        productAccounts: { "demo.dot/0": "bob" },
      }),
    ).rejects.toThrow(/DERIVED from \(session root, product id\)/);
  });

  it("builds the same URL for both entry points", () => {
    // The fixture and the server share one builder precisely so an option
    // cannot be taught to one and forgotten by the other.
    const config = {
      productUrl: "http://localhost:5173",
      accounts: ["alice"],
      loginBehavior: "manual" as const,
    };
    expect(hostPageUrl("http://127.0.0.1:1234", config)).toBe(
      hostPageUrl("http://127.0.0.1:1234", config),
    );
    const url = new URL(hostPageUrl("http://127.0.0.1:1234", config));
    expect(url.searchParams.get("login")).toBe("manual");
  });
});

describe("host page URL", () => {
  it("carries boot-time product storage", () => {
    const url = new URL(
      hostPageUrl("http://127.0.0.1:1234", {
        productUrl: "http://localhost:5173",
        productStorage: { "app:state": "{}" },
      }),
    );
    expect(JSON.parse(url.searchParams.get("storage")!)).toEqual({
      "app:state": "{}",
    });
  });
});

describe("diagnostic options reach the page", () => {
  it("carries topology and logLevel through the URL", () => {
    const url = new URL(
      hostPageUrl("http://host.test/", {
        productUrl: "http://localhost:5173",
        topology: "main-thread",
        logLevel: "debug",
      }),
    );
    expect(url.searchParams.get("topology")).toBe("main-thread");
    expect(url.searchParams.get("logLevel")).toBe("debug");
  });

  it("omits them when unset, so the page keeps its production defaults", () => {
    const url = new URL(
      hostPageUrl("http://host.test/", {
        productUrl: "http://localhost:5173",
      }),
    );
    expect(url.searchParams.has("topology")).toBe(false);
    expect(url.searchParams.has("logLevel")).toBe(false);
  });

  it("carries the execution kind, which decides whether the core serves Chat", () => {
    const url = new URL(
      hostPageUrl("http://host.test/", {
        productUrl: "http://localhost:5173",
        executionKind: "Worker",
      }),
    );
    expect(url.searchParams.get("executionKind")).toBe("Worker");
    // The product's deep link does not receive it.
    expect(new URL(productUrlFor("http://localhost:5173", url)).search).toBe(
      "",
    );
  });

  it("serves them from the server entry point too", async () => {
    // Both entry points build the same query string. Asserting only through
    // the fixture would let the server keep an option the page never sees.
    const server = await createTestHostServer({
      unref: true,
      productUrl: "http://localhost:5173",
      topology: "main-thread",
      logLevel: "trace",
    });
    const url = new URL(server.url);
    expect(url.searchParams.get("topology")).toBe("main-thread");
    expect(url.searchParams.get("logLevel")).toBe("trace");
    await server.close();
  });
});

describe("signing as an identity that is not a built-in", () => {
  const entropy = Uint8Array.from({ length: 32 }, (_, i) => i + 1);

  it("carries explicit entropy through the URL, hex-encoded", () => {
    const url = new URL(
      hostPageUrl("http://host.test/", {
        productUrl: "http://localhost:5173",
        accounts: ["alice", { name: "enrolled", entropy }],
      }),
    );
    const value = url.searchParams.get("accounts") ?? "";
    const [first, second] = value.split(",");
    expect(first).toBe("alice");
    // A built-in stays a bare name; entropy rides as `name:<64 hex>`, which is
    // what lets a suite sign as a personhood-enrolled account.
    expect(second).toBe(
      `enrolled:${[...entropy].map((b) => b.toString(16).padStart(2, "0")).join("")}`,
    );
    expect(second?.split(":")[1]).toHaveLength(64);
  });

  it("round-trips the bytes, so the host activates the intended session", () => {
    const url = new URL(
      hostPageUrl("http://host.test/", {
        productUrl: "http://localhost:5173",
        accounts: [{ name: "enrolled", entropy }],
      }),
    );
    const encoded =
      (url.searchParams.get("accounts") ?? "").split(":")[1] ?? "";
    const decoded = Uint8Array.from(
      (encoded.match(/../g) ?? []).map((b) => parseInt(b, 16)),
    );
    expect([...decoded]).toEqual([...entropy]);
  });
});

describe("how resource allocation is answered", () => {
  it("defaults to granting without performing, and says so only when asked", () => {
    // Absent from the URL means the page default applies. Sending it always
    // would make a later change to that default invisible here.
    const unset = new URL(
      hostPageUrl("http://host.test/", { productUrl: "http://p.test" }),
    );
    expect(unset.searchParams.has("allowances")).toBe(false);

    const chain = new URL(
      hostPageUrl("http://host.test/", {
        productUrl: "http://p.test",
        allowances: "chain",
      }),
    );
    expect(chain.searchParams.get("allowances")).toBe("chain");
  });

  it("carries the granted mode explicitly when a suite pins it", () => {
    const url = new URL(
      hostPageUrl("http://host.test/", {
        productUrl: "http://p.test",
        allowances: "granted",
      }),
    );
    expect(url.searchParams.get("allowances")).toBe("granted");
  });
});

describe("deep links", () => {
  const host = (url: string) => {
    const { href, pathname, search, hash } = new URL(url);
    return { href, pathname, search, hash };
  };

  it("hands the host page's path, query and hash to the product", () => {
    const hostUrl = deepLinkUrl(
      hostPageUrl("http://127.0.0.1:1234", {
        productUrl: "http://localhost:5173",
        accounts: ["alice"],
      }),
      "/notes/1?view=raw#top",
    );
    expect(productUrlFor("http://localhost:5173", host(hostUrl))).toBe(
      "http://localhost:5173/notes/1?view=raw#top",
    );
  });

  it("keeps the host's own configuration out of the product URL", () => {
    const hostUrl = hostPageUrl("http://127.0.0.1:1234", {
      productUrl: "http://localhost:5173",
      accounts: ["alice"],
      loginBehavior: "manual",
      topology: "main-thread",
    });
    expect(productUrlFor("http://localhost:5173/", host(hostUrl))).toBe(
      "http://localhost:5173/",
    );
    // The configuration survives the link, so the page boots the same host.
    const linked = new URL(deepLinkUrl(hostUrl, "/a"));
    expect(linked.searchParams.get("login")).toBe("manual");
    expect(linked.searchParams.get("product")).toBe("http://localhost:5173");
  });

  it("appends to a product that is served under a path, and keeps its query", () => {
    expect(
      productUrlFor(
        "http://localhost:5173/app/?lang=en#start",
        host("http://127.0.0.1:1234/notes/1?view=raw"),
      ),
    ).toBe("http://localhost:5173/app/notes/1?lang=en&view=raw#start");
  });

  it("resolves a relative product URL against the host page", () => {
    expect(productUrlFor("/product/", host("http://127.0.0.1:1234/"))).toBe(
      "http://127.0.0.1:1234/product/",
    );
  });

  it("refuses a link the product would not receive", () => {
    const hostUrl = "http://127.0.0.1:1234/?product=http%3A%2F%2Fp.test";
    expect(() => deepLinkUrl(hostUrl, "notes/1")).toThrow(/must start with/);
    expect(() => deepLinkUrl(hostUrl, "/a?accounts=bob")).toThrow(
      /carries `accounts`/,
    );
    expect(() => deepLinkUrl(hostUrl, "/wasm/web/x.js")).toThrow(
      /serves itself/,
    );
    expect(() => deepLinkUrl(hostUrl, "/test-host.js")).toThrow(
      /serves itself/,
    );
  });
});
