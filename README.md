# Fightcade Native

GTK4/Rust native Linux client groundwork intended to run directly on Wayland.
GTK chooses Wayland when the session exposes `WAYLAND_DISPLAY`; set
`GDK_BACKEND=wayland` to require it explicitly.

The current build provides read-only views for public replay, player-profile,
and ranking data exposed by `https://web.fightcade.com/api/`. The main Lobby
view follows the Windows flow: log in, search and select a room, join or leave,
view players, chat in-channel, set away status, and challenge or accept a
challenge. Credentials and the session cookie are used in memory and are not
saved. The Windows wrapper itself targets the Fightcade web client; the GTK
interface reproduces its lobby flow rather than embedding that web page.

On a match-start event, the client now attempts the Quark UDP rendezvous and
hole-punch handshake and can construct the native `quark:direct` route. This
path has unit-tested packet parsing but has not yet been verified against a live
Fightcade match (the end-to-end UDP handshake is exercised against a local
loopback server); it currently supports direct IPv4 hole punching only,
without UPnP port mapping or a relay fallback. A native FBNeo/Qt6 Linux build
is available from the upstream source submodule; it replaces the supplied
Windows executable and DLLs. The native FBNeo process now starts with an
initial GGPO adapter, but interoperability has not been confirmed in a live
match against Fightcade's Windows client. See [the Linux FBNeo build notes](docs/fbneo-linux.md).

The MIT-licensed upstream GGPO source is vendored with Linux build and UDP
socket portability fixes. Two local sessions complete its P2P handshake,
exchange inputs, and exercise the replay callback in a loopback test. This does
not establish compatibility with Fightcade's Windows GGPO fork or validate
rollback with a real game. See [the GGPO integration notes](docs/ggpo-integration.md).

## Build and run

Install Rust/Cargo and GTK4 development files, then run:

```sh
cargo run
```

Forcing the Wayland backend:

```sh
GDK_BACKEND=wayland cargo run
```

Configure one or more ROM folders from **Emulador → ROMs → Configurar caminhos
de ROM…**. The selection is saved in the user's configuration directory and
passed to FBNeo when a match starts. The Qt emulator keeps its Windows-style
menu bar for game, video, audio, input, and other emulator functions.

Run the local tests with `cargo test`.
