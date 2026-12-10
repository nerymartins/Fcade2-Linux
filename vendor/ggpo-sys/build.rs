// Copyright (c) 2020 FaultyRAM
//
// Licensed under the Apache License, Version 2.0
// <LICENSE-APACHE or http://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or http://opensource.org/licenses/MIT>, at your option. This file may not be copied,
// modified, or distributed except according to those terms.

use std::{
    env,
    error::Error,
    fmt::{self, Display, Formatter},
    io,
    path::Path,
};

#[derive(Clone, Copy, Debug)]
struct BindgenError;

impl Display for BindgenError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("bindgen failed to create `ggponet.h` bindings")
    }
}

impl Error for BindgenError {}

#[derive(Debug)]
enum BuildError {
    Compile(cc::Error),
    Bindgen(BindgenError),
    IO(io::Error),
}

impl Display for BuildError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("build script failed to finish")
    }
}

impl Error for BuildError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Compile(e) => Some(e),
            Self::Bindgen(e) => Some(e),
            Self::IO(e) => Some(e),
        }
    }
}

fn compile_libggpo() -> Result<(), BuildError> {
    let mut build = cc::Build::new();
    #[cfg(unix)]
    const GGPO_PLATFORM_CPP: &str = "libggpo/src/lib/ggpo/platform_linux.cpp";
    #[cfg(windows)]
    const GGPO_PLATFORM_CPP: &str = "libggpo/src/lib/ggpo/platform_windows.cpp";
    #[cfg(windows)] // GGPO queries the `_WINDOWS` macro, which is not always pre-defined.
    let _ = build.define("_WINDOWS", None);
    #[cfg(unix)]
    let _ = build.define("__cdecl", "");
    build
        .include("libggpo/src/include")
        .include("libggpo/src/lib/ggpo")
        .files(&[
            "libggpo/src/lib/ggpo/bitvector.cpp",
            "libggpo/src/lib/ggpo/game_input.cpp",
            "libggpo/src/lib/ggpo/input_queue.cpp",
            "libggpo/src/lib/ggpo/log.cpp",
            "libggpo/src/lib/ggpo/main.cpp",
            "libggpo/src/lib/ggpo/poll.cpp",
            "libggpo/src/lib/ggpo/sync.cpp",
            "libggpo/src/lib/ggpo/timesync.cpp",
            GGPO_PLATFORM_CPP,
            #[cfg(unix)]
            "libggpo/src/lib/ggpo/network/udp.cpp",
            "libggpo/src/lib/ggpo/network/udp_proto.cpp",
            "libggpo/src/lib/ggpo/backends/p2p.cpp",
            "libggpo/src/lib/ggpo/backends/spectator.cpp",
            "libggpo/src/lib/ggpo/backends/synctest.cpp",
        ])
        .cpp(true)
        .std("c++11")
        .flag_if_supported("-Wno-unknown-pragmas")
        .try_compile("GGPO")
        .map_err(BuildError::Compile)
}

fn generate_bindings() -> Result<(), BuildError> {
    let mut builder = bindgen::Builder::default()
        .header("wrapper.hpp")
        .generate_comments(true)
        .opaque_type("GGPOSession")
        .allowlist_type("GGPOSession|GGPO.*")
        .allowlist_function("ggpo_.*")
        .allowlist_var(
            "GGPO_MAX_PLAYERS|GGPO_MAX_PREDICTION_FRAMES|GGPO_MAX_SPECTATORS|GGPO_SPECTATOR_INPUT_INTERVAL",
        );
    #[cfg(unix)]
    {
        builder = builder.clang_arg("-D__cdecl=");
    }
    builder
        .generate()
        .map_err(|_| BuildError::Bindgen(BindgenError))
        .and_then(|bindings| {
            let out_path = Path::new(&env::var_os("OUT_DIR").unwrap()).join("ggponet.rs");
            bindings.write_to_file(out_path).map_err(BuildError::IO)
        })
}

fn main() -> Result<(), BuildError> {
    compile_libggpo().and_then(|_| generate_bindings())
}
