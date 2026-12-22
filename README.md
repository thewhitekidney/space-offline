# space-offline

space-offline is a private server for the EVE Online game client. You bring your own
copy of the game, and this project gives it a server to connect to. The goal is co-op and
PvP with friends, in a universe where bots mine, fight, build and trade the way players
do. It is a free hobby project, written in Rust, and it contains no files from the game.

This project is not affiliated with, endorsed by or sponsored by CCP ehf., CCP Games or
Fenris Creations. EVE Online and related names are their trademarks.

Questions and company: [Discord](https://discord.gg/aY9Cd7wEX).

## What works

You can log in, fly, fit ships, fight, trade, run missions, explore, mine, build things,
and play in fleets and corporations. Most of this has passed scripted tests with the real
game client, and so has most of what player-built structures do. Sovereignty, factional
warfare and the bots are mostly written but less tested. Expect bugs and missing corners.

Two limits to know before you start:

- **The game version must match.** The launcher always installs the newest version. After
  an EVE update, this server may refuse it until the project catches up.
- **Windows is only partly supported.** You can play on a Windows PC that also runs the
  server. Joining somebody else's server from Windows is not supported yet.

The [status page](docs/status/README.md) lists every feature and how well it is tested.

## Pick your path

| You want to | Start here |
|---|---|
| play on a friend's server | [Join a friend](#join-a-friend) |
| run your own server on Linux | [Run your own server](#run-your-own-server) |
| run the server and play on one Windows PC | [the Windows guide](docs/guides/windows.md) |
| host for other people | [the hosting guide](docs/guides/hosting.md) |
| fix or add something | [Contribute](#contribute) |

## Join a friend

There is no public server and no installer. You can only join someone who runs a server
and sets you up on it by hand. You need Linux, and some comfort with a terminal. This is
new: some of the pieces have been tried, but we have no record yet of a player joining this
way from start to finish, so expect to solve problems together.

**What you need:** EVE Online installed through Steam and fully downloaded, Python 3.11
or newer, and GE-Proton10-34 in Steam's `compatibilitytools.d` folder.

**What you need from the host:** an address, a port and a "host key" (one line of text
that proves you reached the right machine). They also have to add your key to their
server. [What the host does](docs/guides/hosting.md#adding-a-player).

Set up once. Close EVE first. If `check` says FAIL, stop and read the line: it says what is
wrong. On newer Ubuntu versions that can be a system setting that blocks the closed network
the game runs in; ask the host before you change it.

```sh
git clone https://github.com/thewhitekidney/space-offline.git
cd space-offline
tools/client-setup.sh check                    # says what is missing, changes nothing
tools/client-setup.sh copy                     # makes a separate copy of the game
# prepare that copy for this server:
python3 -I tools/eve_patch.py apply \
    --client "$HOME/.local/share/eve-offline/prefix/pfx/drive_c/CCP/EVE/tq-offline"
tools/account.sh login                         # choose a name and a new password
ssh-keygen -t ed25519 -f ~/.ssh/eve-offline    # makes your key
```

Send the host the file `~/.ssh/eve-offline.pub`. Never send the one without `.pub`.

Each time you play, use two terminals:

```sh
tools/remote-tunnel.sh ADDRESS PORT --host-key 'THE HOST KEY'   # leave it running
tools/jail-rootless.sh --relay client                          # starts the game
```

After the first time, leave out `--host-key` and what follows it. Your first login
creates your account and character. **Only join a server whose owner you trust**
([why](#safety)).

## Run your own server

You need Linux with Docker and Python 3.11 or newer, about 12 GB of free memory, at least
25 GB of free disk, and EVE installed through Steam and fully downloaded. The server
reads its universe and items from your copy of the game. Close EVE, then:

```sh
git clone https://github.com/thewhitekidney/space-offline.git
cd space-offline
tools/dev.sh --image             # the build tools, in Docker
tools/analysis.sh --build        # the data tools, in Docker
tools/client-setup.sh copy       # a separate copy of the game; your own install is not changed
# prepare that copy for this server:
python3 -I tools/eve_patch.py apply \
    --client "$HOME/.local/share/eve-offline/prefix/pfx/drive_c/CCP/EVE/tq-offline"
# read the universe, items and the rest from it:
tools/analysis.sh python3 -I /work/tools/content.py \
    --client /client --resfiles /client-root/ResFiles --out /work/out/content
tools/dev-world.sh none          # builds and starts a test server; Ctrl-C stops it
```

It worked when you see `eve-server listening on 127.0.0.1:26000`. This is a test world
with cheap items and plenty of ISK. To start the game, keep a normal world and add bots,
go on with [Getting started, step 5](docs/guides/getting-started.md#5-run-the-server-locally).
To play you also need GE-Proton10-34, as above.

## Safety

- **The game runs from a copy.** The tools change only that copy, never the install you
  play online with.
- **On Linux, the game is kept away from the internet.** The launch scripts start it in a
  "jail": a closed network where it can reach this server and nothing else, so it cannot
  contact CCP. Windows has no jail. [How the jail works](docs/guides/jail.md).
- **The jail does not protect you from the server.** A server can run code inside your
  game client, as you. That is why you should trust its owner.
- **Found a security problem?** Report it privately: [SECURITY.md](SECURITY.md).

## Contribute

Most tasks need Docker but no game client. Read the
[contributing guide](docs/guides/contributing.md) and the
[architecture overview](docs/reference/architecture.md). If you use a coding agent, point
it at [AGENTS.md](AGENTS.md). You open a pull request, the checks run, a maintainer
reviews it, and the owner merges it on GitHub under your name. All other documents are in
[the index](docs/README.md).

## What is in this repository

Our own work: the server, the bots, the tools, tables we wrote ourselves, and notes in our
own words on how the game client talks to a server. A few small parts come from other
projects under MIT or zlib terms, and [NOTICE](NOTICE) lists them.

It holds no game files, no art or sound, and no copy of CCP's published Static Data Export
(SDE), which we do not use. The tools read a game you installed yourself, and what they
extract stays on your computer in `out/`, which git ignores.

## Licence

The source is available, but this is not open source. You may use, study, change, share
and run it for free under the [PolyForm Noncommercial License 1.0.0](LICENSE.md) with
[additional terms](LICENSE-additions.md).

- **No money, ever.** Nobody may receive money, or anything worth money, in connection
  with it: no sales, donations, tips, ads, sponsorship, paid access or shared server costs.
- Videos, streams and articles about it are fine, also on channels that earn money, as
  long as they sell nothing connected with it.
- If you share a changed version, or run one that other people connect to, you must offer
  its source under the same terms.

Versions from before 9 November 2026 carry an older licence in their own `LICENSE.md`.

## Thanks

- **EvEJS**, an independent EVE server project. It was a reference for facts about the
  protocol and the game's behaviour, and a source of hints. We checked each fact taken
  from it against the client, and use none of its data files.
- **[Eden](https://github.com/CJ-SPT/Eden)** (MIT), an independent EVE server emulator. It
  is a source of hints too, under [the same rule](docs/eden/README.md): each fact is
  checked against the client, and none of its data files are used.

Our game data (dungeons, sites, spawns, agents, missions, loot) is extracted by our own
tools from the client's files.
