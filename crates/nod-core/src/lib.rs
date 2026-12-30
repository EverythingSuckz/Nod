pub mod ask;
pub mod asked;
pub mod audit;
pub mod batch;
pub mod check;
pub mod context;
pub mod devices;
pub mod diff;
pub mod fsutil;
pub mod install;
pub mod link;
pub mod net;
pub mod past;
pub mod paths;
pub mod prompt;
pub mod race;
pub mod reset;
mod risk;
pub mod settings;
pub mod sign;
pub mod store;

#[cfg(any(test, feature = "test-support"))]
pub mod testing;

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

pub fn quiet(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command
}
