#!/bin/sh
set -eu

root_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
source_dir="$root_dir/vendor/fbneo"
build_dir="$root_dir/target/fbneo-linux"
ggpo_target_dir="$build_dir/ggpo-rust"
build_jobs=${FBNEO_BUILD_JOBS:-2}
cargo_bin=${CARGO:-}

if [ -z "$cargo_bin" ]; then
    cargo_bin=$(command -v cargo || true)
fi
if [ -z "$cargo_bin" ] && [ -x "$HOME/.cargo/bin/cargo" ]; then
    cargo_bin="$HOME/.cargo/bin/cargo"
fi

if [ ! -f "$source_dir/meson.build" ]; then
    printf '%s\n' "FBNeo source is missing. Run: git submodule update --init --recursive" >&2
    exit 1
fi

if ! command -v meson >/dev/null 2>&1 || ! command -v ninja >/dev/null 2>&1; then
    printf '%s\n' "Meson and Ninja are required to build the native FBNeo frontend." >&2
    exit 1
fi

if [ -z "$cargo_bin" ]; then
    printf '%s\n' "Cargo is required to build the GGPO library for native netplay." >&2
    exit 1
fi

for patch_file in "$root_dir"/patches/fbneo/*.patch; do
    if ! git -C "$source_dir" apply --reverse --check "$patch_file" >/dev/null 2>&1; then
        git -C "$source_dir" apply --check "$patch_file"
        git -C "$source_dir" apply "$patch_file"
    fi
done

CARGO_TARGET_DIR="$ggpo_target_dir" "$cargo_bin" build \
    --manifest-path "$root_dir/vendor/ggpo-sys/Cargo.toml" \
    --release

ggpo_archive=$(find "$ggpo_target_dir/release/build/ggpo-sys" -type f -name libGGPO.a -print -quit)
if [ -z "$ggpo_archive" ]; then
    printf '%s\n' "Cargo built ggpo-sys but did not produce libGGPO.a." >&2
    exit 1
fi

if [ -f "$build_dir/build.ninja" ]; then
    meson setup --reconfigure "$build_dir" "$source_dir" \
        -Dfrontend=qt \
        -Dcpp_args=-D__cdecl= \
        "-Dcpp_link_args=$ggpo_archive"
else
    meson setup "$build_dir" "$source_dir" \
        -Dfrontend=qt \
        -Dcpp_args=-D__cdecl= \
        "-Dcpp_link_args=$ggpo_archive"
fi

meson compile -C "$build_dir" -j "$build_jobs"
