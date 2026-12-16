use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use crate::core::config::LinkShortcutConfig;

const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const DETACHED_PROCESS: u32 = 0x0000_0008;

pub fn launch_browser_link(link: &LinkShortcutConfig) -> bool {
    if link.browser_exe.trim().is_empty() || link.url.trim().is_empty() {
        return false;
    }

    let mut cmd = Command::new(&link.browser_exe);
    cmd.args(&link.browser_args)
        .arg(&link.url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS);

    cmd.spawn().is_ok()
}
