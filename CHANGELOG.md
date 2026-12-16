# Changelog

All notable changes to the TrUAPI protocol are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
generated from [Conventional Commits](https://www.conventionalcommits.org/).

## [0.34.0] - 2026-12-15

### Added

- log web view termination, app lifecycle and memory headroom (#2684)
- let a deferred durable transaction wait for a tag its domain fires (#2654)
- implement durable product transactions rfc (#2620)
- add Auto-hide docklet setting (#2658)
- follow the product safe area RFC (#2673)
- carry exported markers as an issue's trail (#2663)
- carry exported markers as an issue's trail (#2661)
- save card faces in the shared renderer (#2484)
- Materials optimization (#2626)
- show the Honour vote and clear sheets (#2495)
- fail a durable transaction once no later block can include it (#2645)
- show the Honour vote and clear sheets (#2496)
- cast and clear Honour votes through the durable engine (#2454)
- name the payment signals a host raises (#2603)
- route wallet and chat chain connections through truapi-provider (#2119)
- route product chain connections through truapi-provider (#2093)
- follow dotNS 2.0.1 grants and name revocations (#2592)
- name the asking product on every confirmation (#2490)
- reach RPC nodes through the native bindings (#1921)
- Materials: iOS implementation (#2561)
- name which run of the app a host signal came from (#2525)
- name which host a signal came from (#2519)
- name a marker rather than spelling it (#2511)
- follow a product notification in Sentry from booking to screen (#2132)
- let the core decide what a host may report (#2467)
- let a product open the notification settings of the app (#2029)
- wire the CASH card and the core to the funding overlay; remove the getcash path (#1355)
- funding overlay screens and provider frame (#1872)
- listed funding providers get remote permissions without a prompt (#2398)
- add /search to list usernames with their Asset Hub records (#2401)
- title product push notifications (#2194)
- close Opened cards and Collectibles with an edge swipe (#2381)
- open Pocket items without a navigation bar (#2379)
- durable PGAS claims for NFT transfers to depend on (#2304)
- funding core integration — bindings, session model, provider listing, worker exits (#1870)
- report a People NetworkSuffix that is not the stack's tld (#2248)
- wire the CASH card and the core to the funding overlay; remove the getcash path (#1345)
- keep a stack on the TLD its bundled descriptor names (#2201)

### Changed

- backport 8 commits into hosts/android (#2662)
- keep the host's progress signals on the device (#2649)
- add the host contract for product rooms that a host stores (#2631)
- keep the host's progress signals on the device (#2650)
- confirm a product's call with a review the core renders (#2594)
- report payment failures from the marker table (#2606)
- report payment failures from the marker table (#2607)
- watch smoldot metrics on smoldot-light 6 (#2593)
- drop __HOST_API_PORT__  (#2331)
- hosts ship a build config that the core reads (#2514)
- group demand under runtime (#2483)
- move grant retention policy to concrete account holders (#2602)
- report a refused and a failed notification from the marker table (#2559)
- report a refused and a failed notification from the marker table (#2557)
- answer paired hosts through the Rust core (#2478)
- sign with a product's own account without a prompt (#2583)
- authorize extrinsic builds through ExtrinsicOrigin (#2580)
- funding screens on PolkadotUI components and native sheets (#2440)
- serve room declarations and feed update (#1724)
- run key derivation and UI flows off the main thread (#2549)
- rotate paired session keys (#2410)
- drop contacts from createTransaction at v0.3 (#2508)
- end paired sessions (#2409)
- pin a reserved stack's chains, assets and contracts to its bundled descriptor (#2202)
- parse host and platform info from JS once (#2421)
- write the V4 signer-payload rule once (#2422)
- drop cached chain data after a wipe (#2020)
- name the io error kinds the table carries (#2494)
- adopt standard-library idioms across the workspace (#2488)
- stop reporting the two host lifecycle signals (#2469)
- stop reporting the two host lifecycle signals (#2468)
- TrUAPI as the only product runtime; drop the faucet top-up (#2370)
- TrUAPI as the only product runtime; drop the faucet top-up (#2371)
- reject a game reminder without calendar access and list the prompts in the reply (#2417)
- declare what every exported marker carries (#2444)
- run the stack through the core and give each stack its own state directory (#2019)
- pay NFT moves after the fee-less move budget (#2345)
- export named conditions instead of free text (#2430)
- funding deposit QR through QRCreationOperation (#2357)
- share one keyed BLAKE2b-256 helper (#2406)
- stop recovering poisoned mutexes (#2405)
- funding flow naming and handler ownership (#2356)
- keep markers that record normal progress on the device (#2403)
- reuse the app's copy in the funding flow (#2395)
- define the privileged products in the core (#2350)
- take the accepted dotNS TLDs from the stack (#2076)
- cancel a funding session through the core's single cancel (#2315)
- rename the expanded card methods to setCardCovered and turnCard (#2353)
- check each chain's genesis hash against the stack descriptor (#2230)
- create background tasks through Spawner::create_task (#2343)
- backport 56 commits into hosts/ios; (#2342)
- flatten the store's interactive write (#2326)
- let a host build add to the core's reserved values (#2024)
- let renderer text name four more typography styles (#2289)
- let only host features retain workers (#2271)

### Fixed

- link whole email addresses in chat messages (#2635)
- answer every product transaction the policy cannot build yet (#2697)
- skip worker notifications when no payment or download is pending (#2337)
- echo a submitted statement to its own product only, until it expires (#2612)
- stop logging cancelled slot renewal as error (#2656)
- queue product prompts until the screen settles (#2438)
- name the nightly build "Polkadot (Nightly)" (#2629)
- show the e2e and native UI results in the nightly prerelease notes (#2608)
- remove two races that flake the Rust workspace tests (#2605)
- narrow the hidden docklet edge strip and pass taps through (#2598)
- resume a stopped chain from storage on native connect (#2163)
- draw the pocket leather light without a second ease (#2555)
- keep a withdrawn allocation's registration and serve it on the next request (#2524)
- stop the Docklet freezing mid-tuck when a chat opens (#2513)
- read and write account-access decisions where the prompt does (#2476)
- show the requesting product's icon on the sign sheet (#2475)
- print REGISTERED once the allowance is at the node's best block (#2274)
- authorize WebView requests off the main thread (#2429)
- retry a dotNS content download that breaks midway (#2434)
- an accepted inbound cancel ends only as refunded (#2451)
- reuse a pending WebSocket on reconnect (#2400)
- keep the host running when a Pocket card render ends right after a face (#2408)
- write secret state files owner-only through one atomic writer (#2404)
- turn docklet auto-hide off by default and open search with the keyboard (#2402)
- move the Docklet alongside every animated navigation transition (#2415)
- skip spa error display on cancellation (#2416)
- gate every Sentry log at the SDK's own boundary (#2360)
- gate every Sentry log at the SDK's own boundary (#2358)
- render and deliver taps on a product connection that is still open (#2275)
- keep product console output on the device (#2332)
- keep product console output on the device (#2333)
- send info host events to Sentry Logs (#2295)
- limit each telemetry log tag to 60 lines a minute (#2313)
- limit each telemetry log tag to 60 lines a minute (#2312)
- draw the Secondary chat card button in theme colours (#2288)

## [0.33.0] - 2026-11-24

### Added

- run any stack on the light client (#2012)
- compose durable transactions through dependencies (#2229)
- title product push notifications (#2195)
- funding overlay screens and activity (#1868)
- let trusted products title their push notifications (#2186)
- draw Pocket card materials (#2222)
- funding core integration — FFI bindings, session model, provider listing, worker exits (#1866)
- core events reach Sentry with their attributes (#2184)
- recover NFT purses after a reinstall (#2166)

### Changed

- cancel a funding session in any state (#2252)
- give a stack its identity and generation (#2017)
- Chat Extension v2 wire (#1723)
- mock host reports unserved chains as unsupported by default (#2260)
- scope contact handles per product (#2228)
- keep databases per stack and expose stacks to JS and native hosts (#2011)
- keep the root entropy behind one type (#2209)
- simplify the durability engine (#2083)
- drop bundled products from the core (#2179)
- emit only the payload versions the client uses (#2227)

### Fixed

- report a scheduled product notification in Sentry from booking to screen (#1945)
- honour require_inputs and keep dispatch inputs out of shell (#2236)
- retry the iOS app launch while SpringBoard restarts (#2259)
- keep the battery watchdog's sleep off the output pipe (#2251)
- open the status bar title menu below the title (#2165)
- run the example editor without Web Workers (#2181)
- derive catalog genesis hashes from bundled specs (#2232)
- tuck the Docklet under the keyboard and hide its Edge glow (#2216)

## [0.32.0] - 2026-11-20

### Added

- ship the links of the known Trinity stacks (#2203)
- core events reach Sentry with their attributes (#2183)
- hosts get core events with their fields named (#2177)
- add an auto-hide switch for the docklet in settings (#2162)
- decide a product's source once; serve archives by the core's rules (#1869)
- run a stack's chains from light specs given at runtime (#2010)
- list the NFT cheques a product created (#2123)
- resolve the materials of the faces a Worker product renders (#2096)
- resolve the materials of a card face (#2094)
- show the Docklet on the chat screen and lift the input above it (#2125)
- build material shaders for OpenGL ES and Metal (#2023)
- expanded card layout implementation (#2087)
- expanded pocket card rfc (#2086)
- refresh the stack descriptor on native hosts (#2015)
- decide which stack descriptor the core runs and refresh it (#2014)
- check materials against the format and the tree limits (#2003)
- keep materials on the device (#1927)
- product manifest reads can refresh past the 24 h cache; funding providers do on every launch (#2118)
- stream cached public profiles (#2032)
- let the chats + button follow the docklet (#2059)

### Changed

- @parity/truapi 0.32.0, @parity/truapi-host 0.32.0, @parity/truapi-provider 0.5.1, @parity/trinity-stack 0.3.0 (#2226)
- encode product frames with the product's own SDK (#2193)
- name every envelope's latest payload in truapi::latest (#2210)
- serve contact usernames to the game product (#2067)
- clear a product's storage when its state is cleared (#2192)
- use HostRuntime with concrete pairing and signing roles (#2185)
- give hosts the device encryption key their contacts encrypt to (#2189)
- serve the Pocket card back and check inline images in the core (#1882)
- refresh the stack descriptor in the wasm core (#2004)
- stream avatars and remove one-shot profiles (#2033)
- resolve materials for the apps (#2047)
- resolve every connect through one path (#2009)
- make content insets follow the Docklet (#2122)
- HostAccounts replaces ProductAuthority (#2039)
- require an Asset Hub chain in the stack (#2091)
- replace the Effect node with Materials (#1861)
- gate the runtime feature in one place (#2078)
- stream public profile avatars (#1843)
- derive variant-name strings instead of matching by hand (#2079)
- provider screens open only when the host opens them; providers only from dotNS, named without a TLD (#2057)

### Fixed

- clear the chat notification when the chat screen resumes (#2190)
- extend the chat input background under the Docklet (#2208)
- share one product subtree request between concurrent callers (#1538)
- every action subscription of a connection hears each action (#2108)
- send statements as 0x-prefixed hex (#2180)
- anchor transaction mortality at the finalized block hash (#2173)
- a bad provider manifest no longer hides the others; type more archive files (#2170)
- limit requests in flight per json-rpc connection (#2129)
- read dotNS over legacy RPC without a chain follow (#2095)
- funding warnings no longer export the session intent (#2127)
- keep chat messages clear of the docked room footer card (#2080)
- draw the scroll edge glass under the status strip (#2043)
- tune the tab bar glass transparency (#2063)
- Collectibles card disappears (#2090)
- Collectibles book animation clipped on smaller screens (#2089)
- build the iOS driver against the typed ProductId (#1957)
- gate cross-product sign_vrf on the context grant, without a prompt for first-party products (#2092)
- announce a funding session started on its best quote under the overlay (#2084)
- keep worker-runtime out of the shared test registry (#2074)

## [0.31.0] - 2026-11-12

### RFCs

- **Accepted:** Personhood identity account

### Added

- bundle the Paseo system parachains as the paseo network (#2058)
- read and publish public profiles (#1844)
- move update to settings (#1925)
- install truapi-host and trinity-stack from GitHub Actions workflows (#2046)
- resolve a Trinity stack from a signed descriptor (#1963)
- tuck the Docklet into the right edge and bring it back (#1989)
- add a ./node entry that runs the pairing host in a worker thread (#1481)
- show contacts' public profile avatars (#1837)
- open and close the Balance card, Pocket cards and Collectibles the same way (#1986)
- open Collectibles inside the Pocket tab as a book (#1979)
- peek the tucked docklet on auto-hide (#1934)
- ask for an optional GitHub username on issue reports (#1981)
- move the screen title and product menu into the status bar (#1854)

### Changed

- @parity/truapi 0.31.0, @parity/truapi-host 0.31.0, @parity/truapi-provider 0.5.0 (#2061)
- take chain config from the Trinity stack (#1964)
- let a product dock its own card in a chat room footer (#1781)
- RemoteAccountHolder for the paired host (#1999)
- one SSO service per paired peer (#1977)
- the core holds the funding facts and host state both apps share (#1983)
- replace deprecated UniFFI trait exports with foreign (#2025)
- resolve public profile metadata (#1838)
- use a concrete task spawner (#1546)
- let a renderer image carry its own bytes (#1862)
- let a Pocket card have a back the user can turn to (#1559)
- report issues as host events through one sender (#1988)
- devicehood derivation change (#1974)

### Fixed

- open network status inside the docklet like iOS (#2008)
- hide navigation bar on Settings root (#2035)
- make the tab switch instant like the system tab bar (#2037)
- wait for the tab's navigation transition before a tab switch (#2038)
- prune dropped preimage and storage change subscriptions (#2028)
- keep every follow in the budget line the host receives (#1992)
- reuse a presented product and confirm before replacing it (#1991)
- share overlapping dotNS reads so a burst holds one follow (#1993)
- clear the dotNS reservation queue before register-name claims (#1691)
- group host events by their name (#1985)
- keep a paired signing host serving when the People chain drops (#1821)

## [0.30.0] - 2026-11-09

### Added

- emit the core marker table for the web hosts (#1971)
- report product notification shown and tapped to Sentry (#1874)
- report product notification shown and tapped to Sentry (#1875)
- say what each follow holding a slot is doing when a connection fills (#1961)
- name accounts and host text through types (#1938)
- publish the crate to crates.io (#1943)
- let the test host approve a product's login request (#1956)
- swipe down to close Pocket product cards (#1832)
- move product and tab title with menu into the status (#1744)
- inject and read a statement's channel, expiry and key (#1935)
- pass deep links from the test host page to the product (#1932)
- load products from the app bundle; funding-only workers; headless worker prompts (#1865)
- read the core's marker table instead of a prefix list (#1907)
- let one test decline a confirmation (#1926)
- Docklet R2 implementation (#1883)
- load verified Bulletin images in the core for native hosts (#1906)
- open Pocket Collectibles inside a turning book (#1886)
- one table decides which markers leave a device (#1797)
- live preimage lookups, product storage seeding and networks on the test server (#1431)
- remove a product chat room from its chat menu (#1562)

### Changed

- @parity/truapi 0.30.0, @parity/truapi-host 0.30.0, @parity/truapi-provider 0.4.0, @parity/trinity-stack 0.2.1 (#1978)
- one WalletAccountHolder owns the signing host's wallet (#1952)
- send game reminder events through the host capture (#1975)
- run every network from its stack descriptor (#1944)
- crypto networks, learned limits, retrying, payout and refunds for the funding screens (#1344)
- name the signing account in legacy-account reviews (#1888)
- remove Browse tab (#1951)
- one HostGrantStore for kept grants (#1688)
- show network status instead of browse in the docklet on every build (#1942)
- carry createTransaction through a chain halt and report ChainUnavailable (#1807)
- apply Rust guidance across the workspace (#1929)
- keep RPC providers off the catalog and light-client chains running (#1793)
- take every test network from its Trinity stack descriptor (#1885)
- prepare and execute EVM contract calls (#1873)
- funding discovery, quotes, progress and deposit instructions (#1318)

### Fixed

- tuck the Docklet at once on a touch outside it (#1962)
- wait out a lost connection for the current block (#1939)
- open a Pocket card from its app when the product publishes no widget (#1955)
- expand the Collectibles page only once the SPA is visible (#1920)
- find contacts renamed to a full username (#1743)
- give Sentry traces sample-rate a float value (#1823)
- reconnect a product that navigates its whole document (#1895)
- take a product's latest room name and icon when it registers again (#1717)

## [0.29.0] - 2026-11-04

### Added

- open Pocket Collectibles with one tap on its card (#1859)
- open collectibles with one tap on its card (#1855)
- fade the pocket in place when collectibles open (#1834)
- connect through truapi-provider, with a light-client backend (#1664)
- reload spa and worker on archive changes (#1817)
- load products from cache first (#1756)

### Changed

- @parity/truapi 0.29.0, @parity/truapi-host 0.29.0, @parity/truapi-provider 0.3.2 (#1879)
- keep the Pocket collection in the core database (#1757)
- encode dotNS contract calls with alloy sol! (#1845)
- funding provider trait, reports and settlement (#1317)
- typed ProductId across hosts (#1721)

### Fixed

- name a follow that has ended, and stop serving spent ids (#1665)
- ask for cleanup when the core database cannot be opened (#1860)
- Pocket card serves as app (#1858)
- push an opened Pocket card onto the Wallet tab so the tab bar stays (#1617)
- open Stash full screen from the Pocket Collectibles card (#1801)
- present the pairing sheet over settings (#1835)
- show the expanded pocket collectibles card in color (#1784)

## [0.28.0] - 2026-10-31

### Added

- keep stacks as build copies and refresh them by policy (#1799)
- listen for NFT payments over the statement store (#1791)
- add web-gateway and evm-explorer service kinds (#1719)
- state dotNS addresses in the descriptor (#1803)
- revoke and refund NFT cheques (#1769)
- deposit NFT cheques and serve the static receive key (#1710)
- move the new chat button to the bottom right of Chats (#1775)
- open a Pocket card's page with its link's page params (#1789)
- create NFT receive keys and cheques (#1700)
- host encrypted storage (#1780)
- open a Pocket card's page with its link's page params (#1772)
- report game reminder lifecycle to Sentry (#1678)
- forward a Pocket link's other params to the card's page (#1771)
- move the new chat button from the chats bar to a floating bottom right (#1746)
- send device CPU, memory, storage, thermal and battery readings to Sentry (#1494)
- send truapi chain and core logs to Sentry on Android and iOS (#1492)
- let products scan codes with the app's scanner (#1383)
- report the follows and the product connections a host is holding (#1690)
- add async host-initiated calls (#1722)

### Changed

- @parity/truapi 0.28.0, @parity/truapi-host 0.28.0, @parity/trinity-stack 0.2.0 (#1829)
- serve NFT purse rebalance_purse, transfer_item and operation status (#1696)
- run the retry loops through one retry function (#1702)

### Fixed

- refuse a URL that is not ASCII (#1824)
- keep the Pocket card face still on drags the page handles itself (#1792)
- refuse a backslash in a URL (#1798)
- stop issue-areas redeclaring github-script's glob (#1813)
- let a player leave a product screen (#1706)
- share a product link on correct network (#1786)
- alarm localization (#1790)
- widget resoluton fallback (#1773)
- add the app version, build and device model to the iOS product UA (#1427)
- restore chat action subscription (#1694)
- resolve a bare product name passed to navigateTo (#1363)

## [0.27.0] - 2026-10-28

### Added

- sign lite registration in the personhood signing context (#1478)
- capture host process start telemetry (#1574)
- refuse a request in a version the host does not know (#1650)
- report game reminder lifecycle to Sentry (#1677)
- expose native host telemetry to products (#1571)
- show product icons and manifest descriptions in chats (#1497)
- expose native host telemetry bootstrap (#1572)
- one ProductConsent for account access (#1591)
- add the polkadot mainnet network preset (#1456)
- watch storage entries at best or finalized heads (#1597)

### Changed

- @parity/truapi 0.27.0, @parity/truapi-host 0.27.0 (#1742)
- report the embedded truapi version in system.info (#1467)
- introduce general-purpose extrinsic construction service (#1669)
- name worker lifecycle requests (#1693)
- serve NFT purse create_items and query_purse (#1656)
- simplify error propagation (#1468)
- create and list NFT purses (#1558)

### Fixed

- find dead chain sockets sooner and send calls waiting on a lost host connection (#1683)
- keep the chat on its opening scroll target while product cards grow (#1704)
- draw Pocket faces and chat widgets the same on iOS and Android (#1447)
- retry native preimage lookups after a miss (#1673)
- request location authorization from iOS when a product asks for it (#1679)
- reload worker script if killed by OS (#1692)
- daylight-saving related tests (#1689)
- let animations run at 120 Hz on ProMotion iPhones (#1663)
- move the open Pocket card instead of hiding it (#1614)
- show a placeholder Humanity card on first launch (#1563)

## [Unreleased]

### Changed

- Integrate pinned Epoca Chat/Profile/Coinage, contacts, receiving and locale callbacks
  with released TrUAPI 0.30 product IDs, wallet ownership, permission service and
  chain providers. Preserve JAM/Validator wire IDs and fail-closed mobile support.
- Move current consent to a fresh storage namespace rather than importing historical
  grants. Keep native permission administration on the released canonical service.
- Preserve CLI attachment custody across transactional session promotion and keep
  main-purse payment reviews interactive even with automatic non-payment approval.

- Integrate published TrUAPI 0.26 with the Epoca JAM, Chat and Profile feature
  layers; retain persisted permission denials and artifact-scoped revocation.
- Keep released balance access at public permission tag 5 and move JAM peer
  access to tag 6, without reinterpreting historical persisted JAM decisions.
- Preserve account-request deadlines when host storage stalls and allow a
  same-identity username refresh without invalidating pending disclosure.
- Generate protocol and platform bindings from the configured `CARGO_TARGET_DIR`.
- isolate the optional PolkaVM runtime in `truapi-polkavm-host`; keep the base
  server and browser asset distribution independent, and pin cooperative update
  deadlines, multi-touch input, and image clipboard output (#540)
- let browser signing hosts request personhood-backed Statement Store
  allowances for products instead of reporting the allocator as native-only
- migrate the generic runtime and Rust client to SDK 0.16's scoped wire codec 3;
  the handshake requires an exact codec match, so product guests built against
  an earlier codec must be rebuilt
- Code-generation verification checks deterministic protocol and host output instead of pinning implementation-text snapshots; generated bindings are compiled and exercised against the runtime.
- integrate the current native SDK with PolkaVM host runtime `0.3.2-rc.9`,
  pinned to `959ad63f7312a2f4598b9f718ccc2516927cbbff`, retaining canonical
  permission administration and live-execution revocation (#540)

### Added

- Backport the trailing `System.hostInfo.truapiVersion` field required by the
  deployed Playground, without importing the remaining unreleased upstream API.
- Add shared native and browser Chat main-purse payment authority, explicit
  payment review and durable receipt state; keep Chat cryptography inside the
  Host rather than product or platform adapters (#709).

- Add `account.deviceChat` for host-private Chat v2 identity binding and
  identity-route sealing/opening through local or paired account authorities,
  guarded by a dedicated, product-scoped Chat-authority permission.
- report local-wallet registration stages and retryable chain-read errors through
  a request-scoped browser callback without resubmitting accepted claims
- expose local signing-wallet username registration and chain-verified identity
  refresh through the browser worker, with native UID proofs and RFC-0004
  X25519 identifier keys
- Generate a transport-neutral `no_std` Rust client with typed request responses,
  subscription interrupts, and host-initiated Renderer subscription codecs.
- Generate complete App, Widget, Worker, and Worker-only method catalogs from
  the canonical protocol schema.
- Host-owned background notification receiving on Notifications actions 2 through 7, with durable consent, revision-fenced watches and receipts, authenticated delivery and activation, and resident native/WASM transport hooks. Receipt results distinguish confirmed OS display from an outstanding display claim; explicit display failures release the claim. Hosts without an adapter explicitly report unsupported.
- Generic Ed25519 notification assertions in bounded standard Gordian envelopes, with opaque byte-leaf digest witnesses and exact chain/channel plus authenticated topic filtering, exposed through `@parity/truapi/notification-envelope`.
- A wallet-free, single-writer browser receiving runtime and immutable execution-scope dispatch. Receiving consent lasts only through its approved watch expiry (at most 30 days); transport leases may renew within that bound without product UI. Native/provider adapters and real-device qualification remain host responsibilities; resident hooks do not imply delivery after a desktop host fully quits.
- Browser host account selection fences all persisted product authorities, including closed products. Explicit logout durably revokes every authority before identity removal; ordinary client closure retains consent. Receiving storage uses reserved key 20 without colliding with the PolkaVM runtime's existing keys.
- Foreground receipts distinguish confirmed OS display from an unresolved durable display reservation. Hosts confirm successful presentation or cancel a known failure; an unknown outcome after restart remains pending until event expiry and must not trigger a competing OS alert. Provider-rendered APNs alerts remain advisory until authenticated local processing.

### Fixed

- Browser receiving synchronizes and revokes each authority scope independently, so account or verified-artifact replacement cannot leave the current enrollment in a revoke/register loop.
- Message catch-up receipts preserve an already queued notification activation until the product explicitly acknowledges its sequence.
- Generated WASM bridges preserve owned `String` parameters instead of emitting unsized `str` arguments.
- Generated host tagged-union codecs preserve explicit SCALE discriminants, including receiving storage slot 20 when slots 13–19 are absent from the generic runtime.
- Swift's unsupported receiving callbacks use the generated native rejection case.

- persist typed Statement Store allowance approvals and denials per product and
  account selector for implicit, idempotent provisioning; explicit requests for
  additional quota retain per-operation confirmation and increase semantics.
  Stop unscoped product background renewal, including previously recorded
  targets, so artifact-scoped revocation cannot be bypassed.
- require separate Chat-authority consent on the local product API as well as
  SSO; existing username-disclosure grants do not authorize Chat operations,
  and denial or revocation blocks subsequent binding, sealing, and opening (#709)
- move the secret-bearing SSO pairing result instead of cloning it (#709)
- keep host-backed allowance helpers available on Wasm with browser-compatible
  polling clocks, while excluding the native-only renewal driver (#540)
- report the immutable PolkaVM runtime revision actually pinned by the optional
  composition crate (#540)
- return a decode error instead of trapping when subscription helpers receive a
  request descriptor
## [0.26.0] - 2026-10-21

### Added

- build scheduled durable transactions through submission policies (#1470)
- fork endpoint overrides and an attest command for e2e suites (#1454)
- let trusted products sign watermarked bytes with the user's account without a prompt (#1548)
- serve top-ups, payments and balance to the core (#1337)
- serve top-ups, payments and balance to the core (#1338)
- resolve local-session usernames from dotNS (#1536)
- funding sessions, host overlay, native bridge and test host (#1315)
- add truapi-host stack commands (#1463)
- add @parity/trinity-stack (#1461)
- draw images in the Pocket face preview (#1445)
- add the stack descriptor crate (#1455)
- host-place Jollity in the chat list (#1417)
- give each product runtime its own chain connection (#1418)
- let a Pocket card's page hide or show the face above it (#1347)
- Hot Reload, open a product from a dev server on the Mac (#1361)
- username dotns lookup (#1289)
- opt-in navigation transcript (TRUAPI_NAVIGATIONS_LOG) (#1162)

### Changed

- @parity/truapi 0.26.0, @parity/truapi-host 0.26.0, @parity/trinity-stack 0.1.0, @parity/ios-host 0.26.0, @parity/android-host 0.26.0 (#1583)
- centralize runtime version conversion (#1421)
- use a ProductId newtype for product identifiers (#1448)
- SSO session and responder services (#1515)
- give Pocket deeplinks a host-owned polkadotapp://pocket URL (#1542)
- recheck balance access on each pushed balance and keep payment errors append-only (#1464)
- account fixes  (#1488)
- split ProductRuntimeHost into ProductConnection and HostSession (#1440)
- sign personhood through PersonhoodSigner (#1435)
- add a Motion device permission (#1002)
- payments by id and balance through host platforms (#1314)
- remove the raw proof context escape hatch (#554)
- normalize runtime API versioned handlers (#1403)
- remove dead-code suppressions (#1401)
- let a granted PreimageSubmit cover each upload without a second prompt (#1093)
- resolve usernames from DotNS on Asset Hub (#1390)

### Fixed

- ring the game reminder at the game's start (#1613)
- clear the two build warnings in ProductBotProvider (#1615)
- keep a Pocket card under the cards below it while it opens and closes (#1554)
- leave the same 16 pt card margin as Android in the Pocket (#1483)
- let trusted products use device permissions without a prompt (#1556)
- report why a chain-head call or follow failed (#1590)
- draw renderer images in chat cards (#1496)
- list a product's chat rooms before its bot is built (#1420)
- open a Pocket card without the host spinner (#1443)
- scope chain follow intents and transaction operations per product (#1482)
- chat requests resolution (#1539)
- let product chat cards and their buttons fill the available width, as on iOS (#1480)
- reuse the pooled People-chain connection for statement submits (#1408)
- stop dropping dotNS pending claims after reservationDuration (#1419)
- run examples that use optional chaining or nullish coalescing (#1489)
- retry failed Pocket and dotNS lookups, stop blocking on unknown card removals (#1047)
- build Bulletin submissions at or after the finalized anchor (#1442)
- bring back the Pocket collectibles card, opening stash (#1377)
- clear the nonminimal_bool clippy lint in the wake signal test (#1412)
- draw Pocket card faces in Berlin Night (#1376)
- bring back the Pocket collectibles card (#1362)
- move a Pocket card to the top of its screen instead of sliding up a copy (#1423)
- unblock the iOS unit tests and prefer the full entry's chat key (#1457)
- drop contact search results whose username does not match the chain (#1436)
- stop an execution's chain close invalidating shared connects (#1422)
- allow polkadotapp navigation (#1416)
- confirm cross-product signatures once per kind and owning product (#1286)
- check username search results against DotNS (#1405)
- anchor Bulletin preimage mortality to finalized blocks (#1397)
- admit a proof context its own product's manifest grants the caller (#1354)
- report the build number in the host version products see (#1173)
- send the host theme to products on the iOS truapi runtime (#1279)

## [0.25.0] - 2026-10-13

### Added

- show the truapi-host version beside the TrUAPI Runtime switch (#1375)
- chat modality on the shared TrUAPI core, with a local e2e launcher (#989)
- enable deeplinking to pocket collection or specific card (#1325)
- let products scan codes with the app's scanner (#1319)
- let products scan codes with the host's viewfinder (#1307)
- let a Pocket card's page hide or show the face above it (#1321)
- route an expanded card's face request to its native host (#1293)

### Changed

- @parity/truapi 0.25.0, @parity/truapi-host 0.25.0, @parity/ios-host 0.25.0, @parity/android-host 0.25.0 (#1387)
- backport 4 commits into hosts/android (#1367)
- port generic durability service to rust (#1301)
- describe chat messages with alt, and show product icons in iOS chats (#1340)
- let a product set what a chat room shows below its messages (#1341)
- @parity/truapi 0.24.0, @parity/truapi-host 0.24.0, @parity/ios-host 0.24.0, @parity/android-host 0.24.0 (#1326)

### Fixed

- serve the host surface from a signing worker host (#1358)
- draw renderer images in chat cards (#1339)
- skip an undecodable peer message instead of failing the wait (#1055)
- draw Pocket card faces in the default theme (#1343)

## [0.24.0] - 2026-10-07

### Added

- add the Pocket modality (#938)
- Jollity SPA integration (#990)
- observe core store queries as streams (#1125)
- add shared chain capabilities over subxt (#1121)
- serve the control surface a product suite drives (#934)
- answer a product account's address from the fixture (#1094)

### Changed

- @parity/truapi 0.24.0, @parity/truapi-host 0.24.0, @parity/truapi-debugger 0.1.11, @parity/ios-host 0.24.0, @parity/android-host 0.24.0 (#1323)
- read, screen and store Pocket cards through the core (#1116)
- disable the native DIM2 weekly game bot (#1211)
- backport 6 commits into hosts/ios (#1188)
- create and restore named sessions (#1124)
- add a core-owned SQLite database for native hosts (#991)

### Fixed

- read immutable copies of the Pocket reconcile sets inside the lock (#1308)
- keep preimage submissions local on a test host (#1291)
- report the app version and build in the host info products see (#1236)
- revert chain for nightly builds (#1192)
- serve the statement-store allowance key from memory within a period (#1097)
- stop the Pocket card flashing black when it opens (#1110)
- look preimages up on the Bulletin node instead of an empty map (#1017)
- read granted product storage from the owner on iOS and Android (#997)

## [0.23.0] - 2026-09-29

### Added

- refresh the relay checkpoints, let the host choose peer connection types (#1046)

### Changed

- @parity/truapi 0.23.0, @parity/truapi-host 0.23.0, @parity/truapi-provider 0.3.1, @parity/ios-host 0.23.0, @parity/android-host 0.23.0 (#1059)
- make storage callbacks and Pocket removal async (#1019)
- run native core tasks on one Tokio runtime (#1018)

### Fixed

- read txExtVersion as the transaction extension version (#1003)
- recover a product and its worker after the WebView renderer dies (#994)

## [0.22.0] - 2026-09-28

### Added

- hold light-client requests until the chain syncs, expose its lifecycle (#1030)
- draw the contact picker (#939)
- draw the contact picker (#907)
- pick a contact, contact them by an opaque handle (#17)
- stop prompting first-party products for remote access (#971)

### Changed

- @parity/truapi 0.22.0, @parity/truapi-host 0.22.0, @parity/truapi-provider 0.3.0, @parity/ios-host 0.22.0, @parity/android-host 0.22.0 (#1045)
- split native.rs into focused native/ submodules (#1027)
- build the native bridge and debug sink without feature flags (#1024)
- Adopt general AGENTS.md guidelines and refactor the Rust workspace to match (#1000)

### Fixed

- follow previewnet through its latest reset (#995)
- prompt blessed products only for device access (#999)
- rebind the port when the listener fails instead of spinning (#983)
- reload a page whose MessagePorts died with WebKit's networking process (#976)
- sign with a product account its owner granted context (#873)
- recover products after the app returns from the background (#974)
- protect permission checks without breaking libraries (#916)
- give the Android preview the real backend identifiers (#975)
## [0.21.0] - 2026-09-24

### Added

- load verifiable on demand in the browser (#922)
- host-supplied wire-debugger dial, plus a make debugger target (#604)
- let a withdrawal reach the paired host that is serving it (#933)
- stop a withdrawn call before it prompts, acts or reaches another party (#927)
- pass the requesting ProductContext to permission prompts (#936)
- stream product frames to a wire debugger behind --debugger (#656)

### Changed

- @parity/truapi 0.21.0, @parity/truapi-host 0.21.0, @parity/truapi-provider 0.2.2, @parity/ios-host 0.21.0, @parity/android-host 0.21.0 (#973)
- build smoldot's secp256k1 tables on first use in the browser (#928)

### Fixed

- mark the debugger private, since it is not published (#911)
- initialize built-in personhood keys (#924)
## [0.20.0] - 2026-09-23

### Added

- chat modality on the shared TrUAPI core (#840)

### Changed

- @parity/truapi 0.20.0, @parity/truapi-host 0.20.0, @parity/ios-host 0.20.0 (#920)

### Fixed

- repair source installs and gate rustdoc (#917)
- stop freezing built-in prototypes (#915)

## [0.19.0] - 2026-09-22

### Added

- add typed script projects (#549)
- a TrUAPI-native test host (#294)
- report a newly paired device to the host (#851)
- let an Android preview name the commit it came from (#882)
- distribute Android nightly and debug builds (#864)
- build an installable Android APK on demand (#858)

### Changed

- @parity/truapi 0.19.0, @parity/truapi-host 0.19.0 (#904)
- Sandbox CLI product scripts by default (#829)
- @parity/truapi-provider 0.2.1 (#871)

### Fixed

- mask the signed download link the distributor prints (#906)
- pass CONTACT_EMAIL to the Android builds (#903)
- balance the delivery preflight, and shellcheck inline action shell (#902)
- reconnect the localhost bridge after its socket dies (#872)
- say why the delivery check refused (#894)
- generate the bindings for every build type, not two (#884)
- hand each reusable workflow the secrets it reads (#860)
- use the application id the Google configuration is built for (#863)
- re-apply deleted paths by removing them, not by patching (#859)
- take the light client's full-node statement replay (#870)

## [0.18.0] - 2026-09-21

### RFCs

- **Accepted:** Wire message type: an explicit byte for trait, method, and leg
- **Withdrawn:** Wire message type: an explicit byte for trait, method, and leg

### Added

- report what a vendored tree owes its source (#824)
- localStorage.subscribe and worker pending operations (#603)
- cancel an in-flight one-shot request from the wire (#843)
- expose the device statement account to host applications (#842)
- resolve the Android core from this tree (#837)
- extend AutoSigning to the product signing APIs and statement proofs (#751)
- let hosts ask whether a product is trusted for remote access (#802)

### Changed

- @parity/truapi 0.18.0, @parity/truapi-host 0.18.0 (#869)
- Authorize browser APIs through Rust permissions (#828)
- Preserve permission decisions in the Rust core (#827)
- Share one localhost WS listener across native product executions (#600)
- route subscriptions through one state lock (#823)
- Add screenshot-triggered issue reports to mobile hosts (#771)

### Fixed

- admit the granting product's own proof context (#850)
- bound the pairing attempt with a deadline (#845)
- stamp the generated client with the host's codec version (#848)
- hand a product destination to the host as a polkadot URL (#832)
- build the core before the distribution workflows build the app (#833)
- record the revision hosts/ios is actually at (#822)

## [0.17.0] - 2026-09-17

### Added

- cap the light client's live connections (#817)
- a label-gated signed build that installs on a phone (#815)
- refresh a vendored host tree from its source repository (#811)
- read the statement renewal ledger, and untrack from a native host (#786)
- serve the Pocket card collection (#706)
- Pocket modality RFC and protocol spec (#609)

### Changed

- @parity/truapi 0.17.0, @parity/truapi-host 0.17.0, @parity/truapi-provider 0.2.0 (#819)
- require versioned wrappers for empty wire payloads (#785)
- restorable Rust cache, wire-table gate in the rust job (#779)
- remove genesis constants (#753)
- publish the iOS host and subscribe the app to its bumps (#758)
- parallel iOS slices, one rustdoc call, deterministic type names (#773)
- cut the Rust test suite from 2m12s to 21s (#767)

### Fixed

- install the Asset Hub genesis hash on the signing role (#729)
- move the published fallback forward and stop it rotting silently (#812)
- advertise the X25519 chat identity key on chain (#814)
- keep one base path on one signer identity (#810)
- keep a later push from cancelling a release commit's CI (#809)
- give the CLI build matrix the generated Rust it cannot compile without (#780)

## [0.16.0] - 2026-09-14

### RFCs

- **Accepted:** Wire message type: an explicit byte for trait, method, and leg

### Added

- Unified Renderer (#633)
- Worker Lifecycle (#632)
- Subscription interrupt (#631)
- notify removed devices (#584)
- add temporary deprecated unwrapped signing (#731)
- address every frame with a (trait, method, message_type) envelope (#357)
- generate typed dispatch and wire conversions (#651)
- resolve the core from this tree for the iOS host (#725)
- warm start on every client (#629)
- wire trace engine, standalone inspector, and in-app panel (#536)
- payload-blind wire-debug tap, sinks, and the codegen decode surface (#295)
- persist /log level (#583)

### Changed

- @parity/truapi 0.16.0, @parity/truapi-host 0.16.0 (#744)
- RFC: Scoped grants in trustedProducts (#454)
- @parity/truapi 0.15.0, @parity/truapi-host 0.12.0 (#732)
- serve inter-host requests through typed handlers (#628)
- @parity/truapi 0.14.0, @parity/truapi-host 0.11.0, @parity/ios-host 0.14.0, @parity/android-host 0.1.0 (#722)
- Clarify TrUAPI README and documentation paths (#721)
- move the request id into the call context (#718)
- @parity/truapi-provider 0.1.0 (#662)
- consolidate Rust boilerplate and move runtime modules (#617)
- speed up UniFFI binding generation (#590)

### Fixed

- bound iframe bootstrap and requests (#665)
- run the bootnode health check when a dispatch asks for it (#691)
- version the persisted session blob and decode the older layouts (#647)
- read lite PoP names in both their dotted and flattened forms (#602)
- derive the reserved person and identity keys under the network suffix (#627)
- remove legacy compatibility fallbacks (#585)
- adopt current People proof contexts (#587)
- announce the boot auth state after the initial session restore (#571)

## [0.13.1] - 2026-09-02

### Changed

- @parity/truapi 0.13.1, @parity/truapi-host 0.10.1, @parity/ios-host 0.13.1 (#581)

### Fixed

- strip the provider xcframework modulemaps (#553)
- resolve the dotNS controller whether the gateway stores a dispatcher or the controller (#564)
- follow previewnet and paseo-next-v2 through their wipes (#579)
- read Resources parameters through view functions (#577)
- clear the active UI slot only while it owns it (#567)
- page dotNS pendingClaims through its (address,uint256,uint256) view (#574)

## [0.13.0] - 2026-09-01

### Added

- rename PreviewNet dotNS TLD from .test to .testnet (#561)

### Changed

- @parity/truapi 0.13.0, @parity/truapi-host 0.10.0 (#568)
- Paste pairing QR images in the host CLI (#552)

## [0.12.0] - 2026-08-31

### Added

- `development_createAccountProof` for raw proof contexts to unblock Humanity as a Product (#457)
- open bump issues on consumer repos when a package is released (#529)

### Changed

- @parity/truapi 0.12.0, @parity/truapi-host 0.9.0, @parity/ios-host 0.12.0 (#555)
- RFC: Host locale subscription (#526)
- fix prebuilt script runner lookup (#532)

### Fixed

- reject unknown wire messages (#547)
- declare the chat worker in the product manifest (#541)
- downgrade response and error payloads to the caller's version (#525)

## [0.11.0] - 2026-08-27

### Added

- prebuilt truapi-host binaries, one-liner installer, and self-update (#516)
- local dev flow — run a product in a browser tab against the CLI host (#510)
- revalidate device permissions against OS state before use (#471)
- expose current product context (#504)
- publish io.parity:truapi-host-android as an AAR (#337)
- auto-grant remote permissions to trusted product labels (#446)
- improve signing-host session lifecycle (#495)

### Changed

- @parity/truapi 0.11.0, @parity/truapi-host 0.8.0 (#530)
- remove legacy single-execution core (#508)
- RFC: Host Identity and Version via `System.host_info` (#177)

### Fixed

- make the CLI release pipeline work end to end (#531)
- clear the sandbox client when the pipe closes (#509)
- persist and restore paired SSO hosts (#501)
- gate tags on a confirmed npm publish (#505)
- derive Pages base path from configure-pages (#500)

## [0.10.0] - 2026-08-24

### Added

- match manifest execution kinds and serve custom chat rendering from a JS host (#459)
- gate WebRTC on a decision resolved before the product realm (#444)
- let a host read what the last renewal pass achieved (#447)
- tell a listener which way its connection closed (#461)
- forward every message variant and add the Android host surface (#453)
- serve product frames headlessly with --serve (#439)
- export createWebSocketProvider for browser clients (#438)
- add the previewnet network preset (#440)
- serve Chat from a JS host as an optional capability (#400)
- implement Chat::register_bot in the shared Rust core (#430)
- native and wasm ChainProvider with WebSocket and embedded smoldot backends (#276)
- retain and expose session identity material (#403)
- gate external navigation on a per-host remote grant
- give AuthState::LoginFailed a typed kind (#401)
- pool allowance slots across personhood collections (#431)
- report renewal targets dropped by an identity change (#423)
- drive statement-store allowance renewal from native hosts (#417)
- yield the named theme from subscribe_theme (#396)
- serve Asset Hub as a chain role (#404)
- support PGAS allowances (#391)
- make ProductContext SCALE-encodable (#392)

### Changed

- @parity/truapi 0.10.0, @parity/truapi-host 0.7.0 (#494)
- Own-account subtree consent gate, deadline bound, and worker dispose fix (#469)
- Person's usernames: read from Asset Hub dotNS instead of the People Chain (rebase of #349) (#426)
- publish 0.7.0 (#450)
- SSO message handling bindings for Mobile hosts (#433)
- Allow webrtc connection for products (#399)
- update Package.swift (#421)
- Add product manifest RFC and host implementation guide

### Fixed

- raise the crate recursion limit for the trait solver (#475)
- accept the test dotNS TLD in product identifiers (#465)
- follow previewnet through its wipe (#455)
- stop a product or host from aborting the process (#452)
- track tunnel liveness by flag, not by dialling (#445)
- satisfy collapsible_match without changing Enter handling (#437)
- narrow the navigation grant to authorizable hosts
- satisfy collapsible_match without changing Enter handling
- advertise the People genesis the chain reports (#416)
- emit the opening auth state and forward session activation (#393)
- resolve product chains against the network preset (#402)
- import the wasm glue by a literal specifier (#394)
- skip v5 signing for supplied VerifyMultiSignature (#374)
- encode the transaction-extension version the runtime declares (#382)

## [0.9.0] - 2026-08-13

### RFCs

- **Accepted:** Proof of Personhood as a product

### Added

- replace the oldest slot when a period is full (#378)
- auto-renew statement-store allowances (#308)
- land RFC-0024 ring VRF key management (#360)

### Changed

- @parity/truapi 0.9.0, @parity/truapi-host 0.6.0 (#381)
- share one extension-info resolver in allowance metadata (#377)
- stop re-reading metadata and rings on every allowance call (#366)
- update ios library to 0.5.0 (#367)

### Fixed

- accept per-network dotNS TLDs in product identifiers (#369)
- deploy the playground under the new dotNS name format (#375)

## [0.8.0] - 2026-08-10

### RFCs

- **Accepted:** Host chain discovery and name resolution

### Added

- implement chain.getChainInfo in the core (#358)
- integrate the Chat modality with the shared Rust core (#326)
- support Extrinsic V5 transaction signing (#333)
- export parse_navigate to native hosts (#340)

### Changed

- @parity/truapi 0.8.0, @parity/truapi-host 0.5.0, @parity/ios-host 0.5.0 (#364)
- RFC 0026: Host chain discovery and name resolution (#354)
- Use canonical types over the native FFI (#345)
- iOS host integration (#330)

### Fixed

- isolate RFC-0022 session and AutoSigning capabilities (#329)

## [0.7.0] - 2026-08-04

### Added

- complete RFC-0022 host cutover (#327)

### Changed

- @parity/truapi 0.7.0, @parity/truapi-host 0.4.0 (#332)

## [0.6.0] - 2026-07-31

### RFCs

- **Accepted:** Account key derivations
- **Accepted:** sr25519 VRF signing for product accounts

### Added

- Android host adapter (android/truapi-host) + hosts/android submodule (#289)
- implement missing signing host fn (#288)

### Changed

- @parity/truapi 0.6.0, @parity/truapi-host 0.3.0 (#325)
- RFC 0023 - Sign VRF (#301)
- RFC 0022: Account key derivations (#296)
- cli host (#264)
- iOS host (#215)
- adopt Send async traits (#312)
- @parity/truapi-host 0.2.1 (#320)

### Fixed

- recheck inclusion instead of re-broadcasting on watch stop (#307)
- stop the broadcast operation returned by host (#318)

## [0.5.1] - 2026-07-21

### Changed

- @parity/truapi 0.5.1 (#302)

### Fixed

- run products on legacy hosts (#300)

## [0.5.0] - 2026-07-20

### RFCs

- **Accepted:** RFC 0004 — Redesign `host_account_create_proof`

### Changed

- @parity/truapi 0.5.0, @parity/truapi-host 0.2.0 (#293)
- RFC: Redesign RingLocation in host_account_create_proof (#18)

### Fixed

- cover Dotli signing regressions (#291)
- prevent stale generated bindings (#287)

## [0.4.1] - 2026-07-16

### Changed

- @parity/truapi 0.4.1 (#284)
- @parity/truapi-host 0.1.0 (#278)

### Fixed

- treat Firefox's masked "null" ancestor origin as hidden (#283)
- updates in diagnosis report + submit report button (#277)
- create tags through API (#282)
- unblock post-merge workflows (#281)

## [0.4.0] - 2026-07-15

### RFCs

- **Accepted:** Coinage Payment User Agent API

### Added

- build, sign, and submit Bulletin preimages in the core (#270)
- add @parity/truapi-host-wasm runtime (#252)
- generate wasm bridge callbacks (#265)
- add platform runtime and host bridge (#250)
- add wire and chain infrastructure (#256)
- add host logic primitives (#255)
- emit Rust dispatcher, wire table, and host callbacks (#254)
- add host capability traits (#249)
- add testing API and versioned wiring (#248)
- add explorer 0.3.2 version snapshot (#242)

### Changed

- @parity/truapi 0.4.0 (#279)

## [0.3.2] - 2026-06-26

### RFCs

- **Withdrawn:** Extended theme subscribe API

### Added

- add @parity/truapi/sandbox bootstrap entry point (#234)
- add explorer 0.3.1 version snapshot (#231)
- version lifecycle tooling (#145)

### Changed

- @parity/truapi 0.3.2
- @parity/truapi 0.3.2
- Playground e2e harness + SCALE codec additions (#238)
- rename Provider type to WireProvider (#235)
- Update diagnosis compatibility statuses (#233)
- Update playground transaction example for DotNS signer (#220)
- Revert "ci: remove redundant build skip env"
- fix
- Bump the actions group with 11 updates (#199)
- Add explorer v0.3.0 version snapshot
- Delete zizmor logs
- Apply zizmor --fix=all
- Preserve logs on timeout, float copy button, hide editor line numbers
- Annotate subscribe example statement and export generated types in Monaco dts
- Drop diagnosis-report changes; keep only the Rust example fixes
- Fix statement-store subscribe example and multi-line diagnosis details
- update ios report (from #189)
- route type-page links through typePath helper
- update ios report (from #182)
- update android report (from #180)
- update web report (from #178)
- update desktop report (from #175)
- improve examples
- fix
- fixes
- fixes
- fixes
- fixes
- fixes
- tmp
- test
- bundle the static export into a handful of chunks
- ss updates
- drop per-run report timestamp; fix docs
- Drop the per-method cancellation feature
- Cancel a processing diagnosis method from the UI
- Submit diagnosis reports via a pre-filled GitHub issue

### Fixed

- use GitHub API to create release tag
- align HostPaymentTopUpError SCALE indices with triangle-js-sdks (#223)
- Simplify the diagnosis run and fix the statement-store submit example (#174)
- remove version bump from cut-version.sh

### Removed

- roll back the CoinPayment (Coinage) host API

## [0.3.1] - 2026-06-17

### Changed

- @parity/truapi 0.3.1 (#228)
- @parity/truapi 0.3.1
- @parity/truapi@0.3.0
- @parity/truapi@0.3.0
- Revert "Add explorer v0.3.0 version snapshot"
- Add explorer v0.3.0 version snapshot

### Fixed

- use GitHub API to create release tag
- correct import paths in explorer 0.3.1 snapshot
- align HostPaymentTopUpError variant ordering with wire protocol
- add MIT license field to workspace and all crates
- remove prepare hooks and add deny.toml from main
- remove prepare hook from truapi-host package

## [0.3.0] - 2026-06-03

### RFCs

- **Accepted:** RFC-0020: Remove `context` from `create_transaction` and mirror in Accounts Protocol
- **Accepted:** Add Coins variant to PaymentTopUpSource
- **Accepted:** Extended theme subscribe API
- **Withdrawn:** Host API root account access
- **Withdrawn:** Simple Group Chat

### Added

- append to matrix instead of override
- extend theme subscribe API with named themes
- proc-macro envelopes + conversion traits
- add Next variant to Version enum
- diagnosis screen + host compatibility matrix (#143)
- show method examples and deep-link to the hosted playground
- require a ```ts example on every trait method
- add version lifecycle tooling and next/ staging module
- host compatibility matrix page
- codegen-driven explorer site with version snapshots (#130)
- implement RFC-0020 Rust types for create_transaction
- add host-side codegen and @parity/truapi-host package (#77)

### Changed

- Use Sr25519 secret keys in PaymentTopUpSource
- Always rebuild the compatibility matrix from the reports alone
- Regenerate compatibility matrix: drop skipped Coin Payment, restore host order
- fix
- fix
- update
- fixes
- Add 'make explorer' to run the explorer dev server locally
- update
- Add 'make matrix' to regenerate the compatibility matrix
- Track per-host diagnosis reports in version control
- update diagnostics
- one at a time
- clean up
- fixes
- improved errors
- update dotli sha
- Replay diagnosis methods and streamline the report action
- auto-test removal
- Add report error column, raise unary timeout, mark Signing/create_transaction web pass
- Expand diagnosis failures, link method breadcrumb to the index
- Deep-link diagnosis, fix host-mode detection, use chain const in signing examples
- improve playground ux
- fix up
- fix up compatibility tests
- @parity/truapi 0.3.0
- cut v0.3.0
- fix
- reduce payment
- IOS report
- simplify matrix builder and host-mode detection
- Update report matrix with android
- Set top_up example amount to 10000
- drop redundant playground link from method example
- Add compatibility parsed reports for web and desktop
- simplify for now
- remove unused Version enum and IntoVersion trait
- update versioned types
- Update RFC index
- Specify deployment environment for Playground (#142)
- Update README references
- Parse diagnosis reports into matrix
- remove JSON-RPC from 0.2.0 snapshot
- Generate diagnosis matrix
- align spec to actual implementation
- Remove RFC 0011-simple-group-chat
- Rfc skill (#131)
- small cleanups extracted from #96 prep work (#124)
- add WELL_KNOWN_CHAINS constants, use in examples (#128)
- Remove RFC 0010-get-root-account
- Notes from 12.05 Working Group Review
- Update 0020-create-transaction.md
- Create 0020-create-transaction.md
- Add Rust trait update checklist item to RFC PR template
- Auto-number RFCs on merge via CI
- complete withChainHeadFollow on Stop instead of erroring
- scope withChainHeadFollow subscriptionId per subscription
- extract withChainHeadFollow, drop `any` from examples, fix GenericError wire
- cargo-doc: serve static.files at site root so rustdoc CSS resolves (#119)
- fall back to ancestorOrigins when referrer is empty (#120)
- sync Cargo.toml version and auto-create GitHub Release (#113)
- render offline UI on GH Pages instead of stuck splash (#118)
- Playground: Monaco editor + rxjs + cargo-doc links + deep links (#116)
- Fix wire ID collision: shift CoinPayment IDs to 136+
- Rename listen_for to listen_for_payment
- RFC 0019: mark as breaking change
- Align RFC 0019 method names and error type with trait renames
- Rename push_notification methods for clarity
- Rename PushNotificationError to HostPushNotificationError
- RFC 0017: remove CoinPaymentInvoice type and align method names
- Remove version field from RFC pseudocode CoinPaymentCheque
- Fix codegen: collect error wrappers for ResultSubscription methods
- Address review comments: remove version field, error aliases, and Resolvable type
- Drop host_coin_payment_ prefix from CoinPayment trait methods
- move notification methods from System to Notifications trait
- implement RFC 0019 scheduled push notifications
- Remove unused PaymentPurse alias and CoinPaymentInvoice type
- Rename HostPaymentRequestRequest to HostPaymentRequest (#83)
- RFC 0017: add CoinPayment host API
- updated tokens with the ones from new design system

### Fixed

- match upstream ThemeName variant order (Custom before Default)
- keep version at 0.3.0 for release
- make PartialPayment top-up error a non-breaking append
- clean up cut-version.sh
- qualify method routes by service
- harden contiguity check and pin multi-version codec indices
- Update Paseo Next V2 Genesis hash
- make examples valid against the generated client
- remove unused HostCreateTransactionWithLegacyAccountRequest
- protocol document
- removed JAM codec mention
- restored indices
- display for RemotePermissionRequest
- fold RFC17 review cleanup
- rename host_push_notification_cancel to push_notification_cancel
- align CoinPayment trait with native async traits

### Removed

- roll back the CoinPayment (Coinage) host API
- remove Version::Next — unused until V2 types exist

## [0.1.0] - 2026-05-15

### RFCs

- **Accepted:** RFC Title
- **Accepted:** Permission Model for Host API
- **Accepted:** Payment Host API
- **Accepted:** RFC-0007: Deterministic Entropy Derivation for Products
- **Accepted:** Statement Store Host API v0.2
- **Accepted:** RFC-0009: Unauthenticated Product Access
- **Accepted:** RFC-0010: W3S Allowance Management in TrUAPI
- **Accepted:** Host API root account access
- **Accepted:** Simple Group Chat
- **Accepted:** RFC-0015: Get User Primary DotNS Name
- **Accepted:** Scheduled Push Notifications

### Added

- reject wire ids that collide with RESERVED_WIRE_IDS

### Changed

- @parity/truapi 0.1.0 — drop --ignore-scripts from install (#91)
- @parity/truapi-0.1.0 (#89)
- @parity/truapi-0.1.0
- Add release template
- Replace release bot with [release: PR title] gate
- Add release workflow to publish @parity/truapi via npm_publish_automation
- ignore generated TS outputs in git (#73)
- Refactor codegen (#68)
- remove public_key from HostGetUserIdResponse
- parse version from type prefix instead of hard-coding V01
- drop "0." from protocol version label
- rewrite to match actual repo structure and RFC CI requirements
- update generated types after macro doc comment changes
- address review: future-proof docs, auto-generate versioned wrapper doc comments
- drop v02 module: merge all types into v01, remove codegen discriminant hack
- tighten SubscriptionError assertions on malformed-receive and provider-close
- collapse observer error to single SubscriptionError type
- fix fmt and regenerate TS client
- Update rust/crates/truapi/src/api/calls.rs
- Update rust/crates/truapi-codegen/src/typescript.rs
- Bump next from 15.5.15 to 15.5.18 in /playground
- rename chainHeadFollow → chainHeadFollowSubscribe
- fix client example return types and regenerate
- regenerate TS client and examples
- fix legacy sign-payload example and fmt
- add V2 HostSignPayloadWithLegacyAccountRequest
- truapi-codegen: emit HexString import in generated client.ts
- add JsonRpc, Theme, ResourceAllocation traits + host_request_login
- add remote_preimage_submit + statement_store_create_proof_authorized
- add host_sign_*_with_legacy_account (wire 34–37)
- rename remote_chain_head_follow → remote_chain_head_follow_subscribe
- fix fmt
- drop host_chat_create_simple_group entirely
- move host_chat_create_simple_group off colliding wire ID 130
- emit plain HexString name + drop dead Uint8Array parsers
- update readme
- update
- align with host-product-sdk via HexString codec, drop dead helpers
- Require truapi interface changes in RFC PRs
- Add RFC validation CI workflow
- Rename deploy-playground CI file
- Fix submodule: recursive for workflows
- PR review
- simplify wire-table
- @parity/truapi: drop unused encodeWireMessage/decodeWireMessage from public surface
- rename /page diagnostics route to /diagnostics
- @parity/truapi: add publish metadata and dispose() handle
- tighten codegen and add v02 RemotePermission::PreimageSubmit
- fix ci
- fixes
- update types
- update
- fixes
- Address PR review findings
- add back doc site
- nit
- fixes
- renaming
- renaming
- rename stuff
- Address PR review findings
- updat rust code
- fix
- Fixes in RFC
- Propagate Rust doc comments to generated TS client
- Tighten review nits: deploy concurrency, BigInt regex, format args
- Pick V1 wrapper in codegen so legacy hosts decode every method
- Auto-respond to host_handshake_request in @truapi/client
- Fix handshake_response payload so the legacy decoder accepts it
- Answer the host's handshake_request to end the retry loop
- Pin handshake to V1 so legacy host-api accepts it
- Make playground reachable when no host is responding
- Add dotli submodule and top-level CLAUDE.md
- Surface subscription id; restore chain-head ephemeral-follow logic
- Add RFC 0012 for scheduled push notifications
- Promote truapi crate, add codegen, drop legacy docsite
- Add dev server proxy for legacy URL redirects
- Prepare for repo rename from truapi-explorer to truapi
- Align v0.2 API definitions with triangle-js-sdks implementation
- Migrate RFC-0014 (Get User Primary DotNS Name) as RFC-0015
- Fix TopicFilter to enum with MatchAll/MatchAny variants
- RFC-0011: Simple Group Chat
- Update RFC index with 0010-allowance entry
- RFC-0010: W3S Allowance Management in TrUAPI
- Migrate feature index and accepted RFCs from triangle-js-sdks
- Migrate PR templates and CONTRIBUTING guide from triangle-js-sdks
- Migrate host-api-protocol design doc from triangle-js-sdks
- Update Contacts API note in v02-changes.md
- Add draggable sidebar resizer with persisted width and double-click reset
- Bump vite to 8.0.8 to patch dev-server path traversal and file-read advisories
- Fix TypeScript narrowing in Fields and Variants map callbacks
- Use CSS grid for Fields and Variants tables to align columns across rows
- Fix long variant/field names overlapping right column on type pages
- Redirect legacy /host-api-explorer URLs to /truapi-explorer
- Promote v0.2 from preview to stable and make it the default version
- Update v02-changes.md with additional document links
- Add README.md
- Add Rust docs and v0.2 change doc
- Add v02 spec
- Change api-spec to v02
- Correct the vite path name
- Rename more thoroughly
- Rename host api to truAPI and add truapi-spec
- Bump brace-expansion
- Bump picomatch from 4.0.3 to 4.0.4
- Bump flatted from 3.4.1 to 3.4.2
- Make mobile friendly
- Clean up types (2)
- Clean up types
- Link types properly (2)
- Link types properly
- Improve readability
- UI improvements
- Replace iframe terminology with sandbox
- Fix GitHub Pages SPA routing
- Remove unused variable in TypesPage
- Add .npmrc to resolve Vite 8 / Tailwind peer dep conflict
- Initial commit: Host API Protocol Explorer

### Fixed

- clippy needless_borrow and stale type import

