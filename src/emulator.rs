use std::io;
use std::path::PathBuf;
use std::process::{Child, Command};

pub fn launch_fbneo(quark_direct_route: &str, rom_directories: &[PathBuf]) -> io::Result<Child> {
    let executable = std::env::var_os("FC2_FBNEO_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("fbneo-linux")
                .join("fbneo")
        });

    let mut command = Command::new(executable);
    command.arg("--quark-direct").arg(quark_direct_route);
    for rom_directory in rom_directories {
        command.arg("--rompath").arg(rom_directory);
    }
    command.spawn()
}

pub fn is_running(child: &mut Option<Child>) -> io::Result<bool> {
    let status = match child.as_mut() {
        Some(process) => process.try_wait()?,
        None => return Ok(false),
    };
    if status.is_some() {
        *child = None;
        Ok(false)
    } else {
        Ok(true)
    }
}
