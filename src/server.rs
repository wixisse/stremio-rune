//! Stremio's streaming server: torrents play through it at 127.0.0.1:11470. On launch the app
//! starts it hidden from the Stremio install when nothing is listening there yet; one started
//! here ends with the app (Windows: a kill-on-close job object; macOS/Linux: a shell that watches
//! the app's process). One already running (the Stremio app's, or `stremio-service`) is used as is.

use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Where the Stremio install keeps its streaming server and libmpv: `%LOCALAPPDATA%\Programs\Stremio`
/// on Windows, `/Applications/Stremio.app/Contents/MacOS` on macOS. On Linux the server is found
/// by `linux_server` (Stremio Enhanced's extracted server, a `stremio-service` install, or
/// `STREMIO_SERVER_DIR`), and libmpv is the system one.
pub fn stremio_dir() -> PathBuf {
    #[cfg(windows)]
    return PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Programs\Stremio");
    #[cfg(target_os = "macos")]
    return PathBuf::from("/Applications/Stremio.app/Contents/MacOS");
    #[cfg(target_os = "linux")]
    return linux_server().map(|s| s.dir).unwrap_or_default();
}

pub fn running() -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], 11470)), Duration::from_millis(300)).is_ok()
}

/// Start the server unless it's up. Blocks briefly (a port check); call off the UI thread.
pub fn ensure() -> Result<(), String> {
    if running() { return Ok(()) }
    #[cfg(target_os = "linux")]
    return ensure_server();
    #[cfg(not(target_os = "linux"))]
    {
        let dir = stremio_dir();
        #[cfg(windows)]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            let mut cmd = Command::new(dir.join("stremio-runtime.exe"));
            cmd.arg(dir.join("server.js")).creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            cmd
        };
        // The server under a shell that stops it once this process is gone, however it ends.
        #[cfg(target_os = "macos")]
        let mut cmd = {
            let watch = r#""$1/node" "$1/server.js" & s=$!; while kill -0 "$2" 2>/dev/null && kill -0 $s 2>/dev/null; do sleep 1; done; kill $s 2>/dev/null"#;
            let mut cmd = Command::new("/bin/sh");
            cmd.arg("-c").arg(watch).arg("sh").arg(&dir).arg(std::process::id().to_string());
            cmd
        };
        cmd.current_dir(&dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let _child = cmd.spawn().map_err(|e| format!("Couldn't start Stremio's streaming server from {} ({e})", dir.display()))?;
        #[cfg(windows)]
        end_with_app(&_child);
        Ok(())
    }
}

/// A streaming server found on Linux: its folder, the JS runtime to run it with, and the script.
#[cfg(target_os = "linux")]
struct Server { dir: PathBuf, program: PathBuf, script: String }

/// Node for Stremio's server: an explicit `NODE`, a bundled one beside the server, `PATH`,
/// mise's shims/installs (the usual Omarchy way to have Node), fnm/nvm, then the system paths.
#[cfg(target_os = "linux")]
fn find_node(bundled: Option<PathBuf>) -> Option<PathBuf> {
    let exe = |p: PathBuf| p.is_file().then_some(p);
    if let Some(n) = std::env::var_os("NODE").and_then(|n| exe(PathBuf::from(n))) { return Some(n) }
    if let Some(n) = bundled.and_then(exe) { return Some(n) }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) { if let Some(n) = exe(dir.join("node")) { return Some(n) } }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        if let Some(n) = exe(home.join(".local/share/mise/shims/node")) { return Some(n) }
        // mise installs Node under ~/.local/share/mise/installs/node/<version>/bin/node.
        if let Ok(vers) = std::fs::read_dir(home.join(".local/share/mise/installs/node")) {
            let mut bins: Vec<PathBuf> = vers.flatten().map(|e| e.path().join("bin/node")).filter(|p| p.is_file()).collect();
            bins.sort();
            if let Some(n) = bins.pop() { return Some(n) }
        }
        for p in [".local/bin/node", ".local/share/fnm/aliases/default/bin/node", ".nvm/current/bin/node"] {
            if let Some(n) = exe(home.join(p)) { return Some(n) }
        }
    }
    ["/usr/bin/node", "/usr/local/bin/node", "/usr/bin/nodejs"].iter().find_map(|p| exe(PathBuf::from(p)))
}

/// `~/.config/stremio-enhanced/streamingserver` (Stremio Enhanced's extracted server),
/// `~/.config/stremio/server`, `stremio-service` installs, or `STREMIO_SERVER_DIR`.
#[cfg(target_os = "linux")]
fn linux_server() -> Option<Server> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::var_os("STREMIO_SERVER_DIR") { dirs.push(PathBuf::from(d)) }
    if let Some(c) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))) {
        dirs.push(c.join("stremio-enhanced/streamingserver"));
        dirs.push(c.join("stremio/server"));
    }
    for d in ["/opt/stremio-service", "/usr/lib/stremio-service", "/usr/lib/stremio", "/opt/stremio", "/usr/local/lib/stremio"] {
        dirs.push(PathBuf::from(d));
    }
    for dir in dirs {
        let bundled = dir.join("node");
        for name in ["server.js", "server.js.js"] {
            if !dir.join(name).is_file() { continue }
            // Stremio Enhanced names the extracted script `server.js.js`; both run under Node.
            let program = find_node(bundled.is_file().then(|| bundled.clone()))?;
            return Some(Server { dir, program, script: name.into() });
        }
    }
    None
}

/// Run the found server under a shell that stops it once this process is gone, however it ends.
#[cfg(target_os = "linux")]
fn ensure_server() -> Result<(), String> {
    let Some(s) = linux_server() else {
        return Err("Couldn't find Stremio's streaming server: install stremio-service or Stremio Enhanced, or set STREMIO_SERVER_DIR to the folder with server.js".into())
    };
    let watch = r#""$1" "$2" & s=$!; while kill -0 "$3" 2>/dev/null && kill -0 $s 2>/dev/null; do sleep 1; done; kill $s 2>/dev/null"#;
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(watch).arg("sh").arg(&s.program).arg(&s.script).arg(std::process::id().to_string());
    cmd.current_dir(&s.dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn().map_err(|e| format!("Couldn't start Stremio's streaming server from {} ({e})", s.dir.display()))?;
    Ok(())
}

/// Put the server in a job that Windows kills when this process exits, however it exits. The
/// job handle is deliberately never closed: the process exiting closes it.
#[cfg(windows)]
fn end_with_app(child: &std::process::Child) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() { return }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
        AssignProcessToJobObject(job, child.as_raw_handle());
    }
}
