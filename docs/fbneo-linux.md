# Native FBNeo on Linux

The project tracks the official FBNeo source as a submodule pinned to
`fae4b15020e11ab51d6c1973d3c4a6e7c41f93ac`. Build its native Qt frontend with:

```sh
git submodule update --init --recursive
./scripts/build-fbneo-linux.sh
```

Set `FBNEO_BUILD_JOBS` to change the default two parallel build jobs.

The build requires Meson, Ninja, a C/C++ toolchain, Qt 6, SDL 3, and OpenGL
development files. It produces `target/fbneo-linux/fbneo`; it does not use the
provided Windows executable, DLLs, DirectX, or Wine. Qt 6 and SDL 3 provide the
native Linux window/input/rendering path in place of the Windows-specific
graphics backend.
The native binary has been built and launched on Wayland without a ROM; this
confirms frontend startup only, not game execution or online compatibility.
The lobby now passes a negotiated `quark:direct` route to the native FBNeo
process. Set `FC2_FBNEO_PATH` to override the default binary path and
`FC2_FBNEO_ROM_PATH` to set a ROM search directory when launching a match.
Alternatively, configure up to 21 ROM search folders in the client using
**Emulador → ROMs → Configurar caminhos de ROM…**; the selection is persisted
for later launches.

The Qt frontend retains FBNeo's menu-bar organization and shared menu
implementation (`Game`, `Video`, `Audio`, `Input`, `Misc`, and `Help`) rather
than substituting the SDL overlay menu. Its data root is
`$XDG_DATA_HOME/fightcade/emulator/fbneo` (normally
`~/.local/share/fightcade/emulator/fbneo`), with `config`, `roms`, `support`,
`recordings`, `savestates`, and `screenshots` organized beneath it.

On first launch, existing directories under the earlier
`$XDG_CONFIG_HOME/fbneo-qt6` location are linked into the new layout when a
matching destination does not already exist. This preserves existing settings,
ROMs, recordings, and save states without moving or copying them. The native
client's ROM-path list is stored separately in
`$XDG_CONFIG_HOME/fightcade-native/rom-paths`.

The build script applies the tracked Qt debug-global, GGPO-integration, and
data-layout patches to the upstream source.

FBNeo is subject to the license in `vendor/fbneo/src/license.txt`, which
prohibits commercial profit, requires public distribution of source changes,
and forbids distributing ROMs without the right to do so. No ROMs are bundled.
Any future distribution must include the complete license text and comply with
the upstream and third-party component terms.

The build now includes the initial direct-match and GGPO callback integration.
The native binary and Rust client compile, but no real game session has been
tested; Quark-to-GGPO interoperability, rollback with a real ROM, and a live
Fightcade peer still need validation before online play can be claimed.
