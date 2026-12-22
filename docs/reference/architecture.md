# Architecture overview

One server process holds one world in memory. Game clients and bots connect to it over
TCP and speak the same protocol. This page is the map; the linked pages hold the detail.

```mermaid
flowchart LR
  subgraph clients["Clients (other processes)"]
    EVE["EVE client"]
    BOTS["eve-bots<br/>one thread per bot"]
  end
  subgraph server["eve-offline-server (one process)"]
    CONN["game connections :26000<br/>one thread each"]
    CHAT["chat :5222"]
    GW["public gateway :8443"]
    WORLD[("the world<br/>Registry, one RwLock")]
    CLOCK["world clock<br/>every 250 ms"]
    PUSH["writer threads<br/>one outbox per connection"]
    SAVER["world-saver thread"]
  end
  BUNDLE["out/content<br/>extracted from your client"]
  TABLES["content/<br/>tables we wrote"]
  FILE[("world file")]

  EVE --> CONN & CHAT & GW
  BOTS --> CONN & CHAT & GW
  CONN -->|"calls"| WORLD
  GW -->|"checks the session"| WORLD
  WORLD -->|"who is in which room"| CHAT
  CLOCK -->|"runs the stages"| WORLD
  CONN -->|"messages for others"| PUSH
  CLOCK -->|"messages that are due"| PUSH
  PUSH --> EVE & BOTS
  CLOCK -->|"snapshot every 5 s, if changed"| SAVER --> FILE
  FILE -->|"at start"| WORLD
  BUNDLE & TABLES -->|"at start"| WORLD
```

The flags `--chat` and `--gateway` turn chat and the gateway on (`tools/dev-world.sh` passes
both). Two more listeners are off unless you ask for them: the admin web page (`--admin`) and the
portrait image server (`--image-server`). Every flag is in
[launch-and-env.md](launch-and-env.md).

## How a request travels

1. A connection thread reads one frame (`conn.rs`), and `dispatch.rs` decodes it.
2. The thread takes the world lock. Some calls that only read take it shared; all others
   take it alone.
3. `service.rs` finds the service by name in its `DOMAINS` table and calls the handler in
   `service/`. The handler calls the game logic in a module at the crate root.
4. Messages for other players go into their outboxes, and writer threads send them. The
   thread releases the lock, then writes its own player's reply. Nothing writes to a game
   socket while it holds the world lock.

The world clock does what nobody asked for: modules cycling, damage, mining, NPCs, jumps,
skill training. Each is a row of `STAGES` in `tick.rs`, run in order. The clock lets go of
the world lock between groups of stages, so requests get in between. Work done under the
lock must be short, because everybody else waits for it. The rules for the threads and
locks are in [threads-and-locks.md](threads-and-locks.md).

## The crates (`server/crates/`)

| crate | job |
|---|---|
| `eve-marshal`, `eve-proto`, `eve-rowset`, `eve-inflate` | the wire format: values, packets and frames, row sets, compression |
| `eve-xmpp` | the chat wire format, and a small chat client |
| `eve-crypto` | the only place that uses an outside crate (`getrandom`) |
| `eve-server` | the core: connections, the world, all game systems, chat, gateway, saving |
| `eve-mod-econ`, `eve-mod-world` | our own rules on top of the core: extra drops, world settings |
| `eve-offline-server` | the program you run: `eve-server` plus those two modules |
| `eve-bot` | the bots. They play over the network, but use `eve-server` as a library for shared code and data types |
| `eve-dns` | the small name server the jailed client uses |
| `eve-probe` | a test client with no graphics |

A module (`eve_server::module`) adds rows to the core's tables: services, clock stages,
commands, hooks. The core does not know which modules exist.

## Data

- **`out/content/`** is extracted from your own client by `tools/content.py`: the
  universe, items, NPCs, agents. It is never committed. Without it the server runs on
  invented test rows. See [content-bundle.md](../guides/content-bundle.md).
- **`content/`** is what we write ourselves: policy and tuning. Defaults are compiled into
  the server; a file in the `--authored` directory wins.
- **The world file** (`var/world.dat` in the launch scripts, `var/dev/world.dat` for a dev
  world) is one text file. It is replaced whole, so a crash leaves the old or the new one,
  never half. A crash can lose the last few seconds of play. See
  [world-state.md](world-state.md).
- **The ledger** (`<world file>.ledger/`) is a folder of daily files beside it, with the
  wallet journal, market trades and closed orders.

## On the network

A prepared client does not encrypt the game protocol. Play across the internet goes
through an SSH tunnel ([hosting.md](../guides/hosting.md)).

## The folders

| path | what is there |
|---|---|
| `server/` | the Rust workspace: the crates above |
| `tools/` | shell and Python tools: build, data extraction, jail, client launch, client tests, the gate |
| `content/` | the tables we write ourselves |
| `containers/` | the Docker images the tools use |
| `docs/` | guides, reference and status; the index is [docs/README.md](../README.md) |
| `findings/` | tables generated from the client that the docs cite |
| `out/`, `var/`, `logs/` | made on your machine: extracted data, worlds, logs. Git ignores them |

## Where to change things

| you want to change | look in |
|---|---|
| how a client call is answered | `eve-server/src/service/`: parsing and replies only |
| the rules of a game system | the module of that name in `eve-server/src/`; its tests go there too |
| something that happens over time | a row in `tick.rs` `STAGES` |
| what is saved | `store.rs`, `delta_kinds.rs` |
| a number or a policy | the tables in `content/`, then [tuning.md](tuning.md) |
| how a bot behaves | `eve-bot/src/`: roles are listed in `roles.rs` |

Outside crates need an owner decision: [dependencies.md](dependencies.md). The area list
with code roots and hot files is in [contributing.md](../guides/contributing.md), section
10.
