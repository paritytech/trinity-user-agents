# People chain RPC nodes for Trinity apps

Trinity apps, such as the Jollity game, reach the People chain through public RPC nodes. A game starts at a set time, so its players open the app and connect within the same minute, and a player's phone may connect to the same node as every other player. This page lists what a People chain RPC node needs to serve a game of 1,000 players at once.

## Load at game start, per 1,000 players

| | At peak |
|---|---|
| WebSocket connections | about 3,000 (3 per player) |
| Requests per second | about 3,700 |
| of which `chainHead_v1_storage` (state reads at a block) | about 1,300 |
| of which `chainHead_v1_unpin` (a client releasing a block it was following) | about 1,200 |
| of which `statement_submit` (game messages) | about 140 |
| of which `chainHead_v1_call` (runtime calls) | about 130 |
| CPU | about 4 cores |
| Memory | about 2 GB above the node's usual use |
| Network out | about 225 Mbit/s |

The peak starts a minute before the game and lasts its first few minutes. Players who sign up for a game do so in the minutes before registration closes, at less than half this load.

A connection that follows the chain with `chainHead_v1_follow` unpins each new block once it has read it. So unpins and most state reads grow with the number of connections times the block rate: these figures are for one block every 2 seconds.

## Node configuration

Pass these flags to the People chain node, before any `--` on its command line: `polkadot-parachain` hands the flags after `--` to its embedded relay chain node.

| Flag | Default | Set to | Why |
|---|---|---|---|
| `--rpc-max-connections` | 100 | 4000 | 3,000 connections at peak per 1,000 players, plus other users and reconnects; to serve more players, add nodes rather than raise this (see Larger games) |
| `--max-runtime-instances` | 8 | 32 | when 8 runtime calls are already running, each further call builds a new runtime instance and the node logs `Ran out of free WASM instances`; 32 is the most the node accepts |
| `--rpc-rate-limit` | off | off, or at least 600 calls per minute | the limit counts calls per minute on each connection, and a connection makes several requests a second at game start |
| `--enable-statement-store` | off | on | game messages go through the statement store |
| `--rpc-methods` | auto | `safe` | on localhost `auto` also serves unsafe methods, which a proxy on the same machine would pass on; the API groups below stay available under `safe` |

The node must answer these API groups, which `rpc_methods` lists: `chainHead_v1_*`, `transaction_v1_*`, `chainSpec_v1_*` and `statement_*`.

## Hardware

- 8 CPU cores: 4 for the game peak and the rest for sign-up bursts and the node's own work.
- 16 GB of memory.
- A 1 Gbit/s network link.

## Load balancer or reverse proxy

- Allow at least as many WebSocket connections as all the nodes behind it accept together.
- Keep idle WebSocket connections open for several minutes: a player stays connected from opening the app until leaving the game, with quiet stretches between turns.

## Larger games

The load grows with the number of players. 1,000 players took about 4 cores in total. One 8-core node with about 4,450 connections, during a 5,000-player sign-up, ran out of CPU and stopped. For more than 1,000 players, put several nodes behind the endpoint, about one 8-core node per 1,000 players.

## Check your node

1. Call `rpc_methods` and check that every API group above is listed.
2. Check the flags above in your node's command line.
3. During a game, watch the node's Prometheus metrics (port 9615 by default): open connections are `substrate_rpc_sessions_opened` minus `substrate_rpc_sessions_closed`, against `--rpc-max-connections`, and `substrate_rpc_calls_time` shows how long calls take. A `Ran out of free WASM instances` warning in the log means runtime calls have outgrown `--max-runtime-instances`.

## How these figures were measured

A Jollity game on Paseo Next v2 on 17 December 2026 at 14:00 UTC, with 1,000 bots, each running the deployed Jollity app in its own `truapi-host` and connecting over RPC to `wss://paseo-people-next-system-rpc.polkadot.io`. That endpoint has two `polkadot-parachain` nodes (stable2611, 8 cores each); the figures are for both together, less what they served before the game. All 1,000 bots signed up, played and reported. The load test is in [polkadot-pop-e2e](https://github.com/paritytech/polkadot-pop-e2e/tree/main/packages/load-tests) ([run](https://github.com/paritytech/polkadot-pop-e2e/actions/runs/50059797261)).
