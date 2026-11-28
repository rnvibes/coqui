//! A local launch channel forwards capture requests to the running Coqui session. The channel carries only an
//! open-window action; note contents and credentials never pass between processes.

use tauri::{AppHandle, Manager, Runtime};

#[cfg(unix)]
fn send_action(stream: &mut impl std::io::Write, capture: bool) -> std::io::Result<()> {
    stream.write_all(if capture { b"C" } else { b"S" })
}

#[cfg(unix)]
fn receive_action(stream: &mut impl std::io::Read) -> std::io::Result<bool> {
    let mut action = [0];
    stream.read_exact(&mut action)?;
    match action[0] {
        b'C' => Ok(true),
        b'S' => Ok(false),
        _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "unknown window action")),
    }
}

/// Forward before initializing AppKit, so a second launch cannot activate a second app or expose its main window.
pub fn forward(identifier: &str, capture: bool) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        #[cfg(target_os = "macos")]
        let root = std::env::var_os("HOME").map(std::path::PathBuf::from).map(|p| p.join("Library/Caches"));
        #[cfg(not(target_os = "macos"))]
        let root = std::env::var_os("XDG_CACHE_HOME").map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from).map(|p| p.join(".cache")));
        if let Some(path) = root.map(|p| p.join(identifier).join("session.sock")) {
            if let Ok(mut other) = UnixStream::connect(path) {
                return send_action(&mut other, capture).is_ok();
            }
        }
    }
    false
}

/// False means another instance accepted this launch; the caller can exit before showing a window.
pub fn start<R: Runtime>(app: &AppHandle<R>, capture: bool) -> Result<bool, String> {
    #[cfg(unix)]
    {
        use std::os::unix::{fs::FileTypeExt, net::{UnixListener, UnixStream}};
        use std::os::unix::fs::PermissionsExt;
        let directory = app.path().app_cache_dir().map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        let path = directory.join("session.sock");
        if let Ok(mut other) = UnixStream::connect(&path) {
            send_action(&mut other, capture).map_err(|e| e.to_string())?;
            return Ok(false);
        }
        if let Ok(file) = std::fs::symlink_metadata(&path) {
            if !file.file_type().is_socket() { return Err("the Coqui session channel is occupied by another file".into()); }
            std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        let listener = UnixListener::bind(&path).map_err(|e| e.to_string())?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        let app = app.clone();
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                let Ok(mut connection) = connection else { break };
                let _ = connection.set_read_timeout(Some(std::time::Duration::from_secs(1)));
                let Ok(capture) = receive_action(&mut connection) else { continue };
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if capture { let _ = crate::capture::open(&handle); }
                    else { let _ = crate::session::session_show_main(handle); }
                });
            }
        });
    }
    Ok(true)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn launch_actions_arrive_intact_without_a_gui_or_payload() {
        use std::os::unix::net::UnixStream;
        for capture in [true, false] {
            let (mut sender, mut receiver) = UnixStream::pair().unwrap();
            send_action(&mut sender, capture).unwrap();
            assert_eq!(receive_action(&mut receiver).unwrap(), capture);
        }
        assert!(receive_action(&mut &b"?"[..]).is_err());
        assert!(receive_action(&mut &b""[..]).is_err());
    }
}
