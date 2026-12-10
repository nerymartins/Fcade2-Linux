# GGPO integration notes

## What GGPO does

GGPO is a deterministic rollback networking layer, not an emulator. The game
provides callbacks to save and restore its complete state, capture local input,
advance one simulation frame, and free state snapshots. GGPO exchanges inputs
with peers and predicts missing remote inputs so simulation can continue.

Each frame has a saved state and a combined input for all players. When a late
remote input differs from its prediction, GGPO loads the state at the first
incorrect frame, resets input prediction, and invokes the frame-advance callback
to replay the affected frames. The emulator must therefore be deterministic,
and snapshots must cover all mutable state that can affect later frames.

## Upstream API and protocol

The upstream C API starts a session with callbacks, a game identifier, player
count, input size, and a local UDP port. The application then adds a local
player and each remote player. A remote player entry carries its player number,
IPv4 address, and UDP port. GGPO reports connection, synchronization, running,
disconnect, and time-sync events asynchronously through the event callback.

The P2P backend performs a UDP synchronization handshake before running. While
running, it sends compressed input changes and acknowledgements, along with
periodic quality reports and keepalives. It tracks confirmed frames and
disconnect status across the player queues. These are implementation details of
this upstream source revision, not a promise of compatibility with every GGPO
fork.

## Fightcade adaptation

Fightcade's `quark:direct` route supplies a peer rendezvous identity and local
port. The Linux client completes Quark rendezvous first, passes the returned
peer IPv4 address and UDP port to the native FBNeo process, and creates the
upstream GGPO session after loading the selected game.

The supplied Fightcade build uses a modified GGPO API that accepts peer
connection details when starting a session. Upstream instead creates the
session first and configures players with `ggpo_add_player`; the Linux client
adapts at that API boundary. This port vendors upstream GGPO under its MIT
license and fixes its Linux platform and socket build path. A local two-session
test confirms that upstream completes its own P2P handshake, exchanges inputs,
and invokes its replay callback when remote inputs arrive late. Its dummy
game-state callbacks do not validate restoration of a real emulator state.

## Validation status

The initial lobby-to-Quark-to-FBNeo launch flow, GGPO callbacks, and Linux
build are implemented. The C++ integration compiles and the UI binary starts,
but rollback has not been exercised with an actual FBNeo game state. No live
Fightcade peer test has confirmed that upstream's UDP wire protocol is
compatible with Fightcade's modified DLL. A legally obtained compatible ROM
and a reachable peer are still required to test that end-to-end.

The adapter follows FBNeo's Fightcade input ordering for two-player digital
controls, shared controls, and DIP state. It currently rejects analog-control
games rather than sending an incompatible packet layout.
