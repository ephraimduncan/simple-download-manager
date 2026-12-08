//! Native Messaging host binary for Chrome and Firefox MV3 WebExtensions.
//! Bridges 4-byte LE framed stdio JSON messages to the app's local Unix socket (`ipc.sock`).

#![forbid(unsafe_code)]

mod install;

use std::io;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use directories::BaseDirs;
use sdm_core::protocol::{HostResponse, read_frame, write_frame};

fn socket_path() -> PathBuf {
    BaseDirs::new()
        .map(|b| b.home_dir().join("Library/Application Support/Simple Download Manager/ipc.sock"))
        .unwrap_or_else(|| PathBuf::from("/tmp/simple-download-manager/ipc.sock"))
}

fn connect_or_retry(path: &PathBuf) -> io::Result<UnixStream> {
    if let Ok(s) = UnixStream::connect(path) {
        return Ok(s);
    }
    // Launch the app if it is installed, then retry briefly.
    let _ = std::process::Command::new("open").args(["-g", "-a", "Simple Download Manager"]).spawn();
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(125));
        if let Ok(s) = UnixStream::connect(path) {
            return Ok(s);
        }
    }
    UnixStream::connect(path)
}

fn run_bridge() -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    let sock_path = socket_path();
    let mut upstream: Option<UnixStream> = None;

    while let Some(frame) = read_frame(&mut reader)? {
        if upstream.is_none() {
            match connect_or_retry(&sock_path) {
                Ok(s) => {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
                    upstream = Some(s);
                }
                Err(err) => {
                    let reply = serde_json::to_vec(&HostResponse::Error {
                        code: "app_not_running".into(),
                        message: format!("Simple Download Manager is not running ({err})"),
                    })?;
                    write_frame(&mut writer, &reply)?;
                    continue;
                }
            }
        }

        let stream = upstream.as_mut().unwrap();
        let mut roundtrip = || -> io::Result<Vec<u8>> {
            write_frame(&mut *stream, &frame)?;
            read_frame(&mut *stream)?.ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "eof"))
        };

        match roundtrip() {
            Ok(resp) => write_frame(&mut writer, &resp)?,
            Err(err) => {
                upstream = None;
                let reply = serde_json::to_vec(&HostResponse::Error {
                    code: "ipc_disconnected".into(),
                    message: format!("Lost connection to Simple Download Manager: {err}"),
                })?;
                write_frame(&mut writer, &reply)?;
            }
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--install-manifests") {
        let exe = std::env::current_exe()?;
        let chrome_id = args
            .windows(2)
            .find(|w| w[0] == "--chrome-ext-id")
            .map(|w| w[1].as_str());
        let installed = install::install_macos_manifests(&exe, chrome_id)?;
        for p in installed {
            println!("Installed {}", p.display());
        }
        return Ok(());
    }
    run_bridge()
}

#[cfg(test)]
mod tests {
    use super::install::*;
    use std::path::Path;

    #[test]
    fn manifests_match_chrome_and_firefox_schemas() {
        let bin = Path::new("/Applications/Simple Download Manager.app/Contents/MacOS/sdm-native-host");
        let chrome = chrome_manifest_json(bin, &["chrome-extension://testid/".into()]);
        assert_eq!(chrome["name"], "com.ephraimduncan.simpledownloadmanager");
        assert_eq!(chrome["type"], "stdio");
        assert_eq!(chrome["allowed_origins"][0], "chrome-extension://testid/");

        let ff = firefox_manifest_json(bin);
        assert_eq!(ff["name"], "com.ephraimduncan.simpledownloadmanager");
        assert_eq!(ff["allowed_extensions"][0], "simple-download-manager@ephraimduncan");
    }
}
