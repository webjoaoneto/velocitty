//! Shell detection and session kinds.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::home_dir;

const SHELLS: &[&str] = &[
    "bash", "zsh", "fish", "sh", "dash", "ksh", "tcsh", "nu", "pwsh",
];
const REMOTE_CLIENTS: &[&str] = &[
    "ssh",
    "mosh",
    "mosh-client",
    "sftp",
    "scp",
    "ftp",
    "lftp",
    "telnet",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKind {
    Idle,
    Active,
    Remote,
    Admin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionState {
    pub kind: SessionKind,
    pub command_line: String,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            kind: SessionKind::Idle,
            command_line: String::new(),
        }
    }
}

pub fn classify_pty(pty_fd: Option<i32>, shell_pid: Option<u32>) -> SessionState {
    #[cfg(unix)]
    {
        classify_unix(pty_fd, shell_pid)
    }
    #[cfg(not(unix))]
    {
        let _ = (pty_fd, shell_pid);
        SessionState::default()
    }
}

#[cfg(unix)]
fn classify_unix(pty_fd: Option<i32>, shell_pid: Option<u32>) -> SessionState {
    let Some(fd) = pty_fd else {
        return SessionState::default();
    };
    let pgid = unsafe { libc::tcgetpgrp(fd) };
    if pgid <= 0 {
        return SessionState::default();
    }
    let pgid_u32 = pgid as u32;
    let info = inspect_unix_process(pgid);
    let comm_base = Path::new(&info.comm)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&info.comm)
        .trim_start_matches('-');

    let my_uid = unsafe { libc::getuid() };
    if info.euid == Some(0) && my_uid != 0 {
        return SessionState {
            kind: SessionKind::Admin,
            command_line: info.command_line,
        };
    }
    if REMOTE_CLIENTS.contains(&comm_base) {
        return SessionState {
            kind: SessionKind::Remote,
            command_line: info.command_line,
        };
    }
    if Some(pgid_u32) == shell_pid || SHELLS.contains(&comm_base) || comm_base.is_empty() {
        return SessionState {
            kind: SessionKind::Idle,
            command_line: String::new(),
        };
    }
    SessionState {
        kind: SessionKind::Active,
        command_line: info.command_line,
    }
}

#[cfg(unix)]
struct UnixProcInfo {
    comm: String,
    command_line: String,
    euid: Option<u32>,
}

#[cfg(target_os = "macos")]
fn inspect_unix_process(pid: libc::pid_t) -> UnixProcInfo {
    use std::ffi::CStr;
    use std::mem;

    let mut bsd: libc::proc_bsdinfo = unsafe { mem::zeroed() };
    let ret = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&raw mut bsd).cast(),
            mem::size_of::<libc::proc_bsdinfo>() as libc::c_int,
        )
    };

    let (comm, euid) = if ret == mem::size_of::<libc::proc_bsdinfo>() as libc::c_int {
        let name_cstr = unsafe { CStr::from_ptr(bsd.pbi_name.as_ptr()) };
        let comm_cstr = unsafe { CStr::from_ptr(bsd.pbi_comm.as_ptr()) };
        let name = name_cstr.to_string_lossy();
        let comm = if name.is_empty() {
            comm_cstr.to_string_lossy().into_owned()
        } else {
            name.into_owned()
        };
        (comm, Some(bsd.pbi_uid))
    } else if let Some((comm, uid)) = macos_kinfo_proc(pid) {
        // proc_pidinfo fails for root/setuid processes (e.g. sudo); sysctl KERN_PROC_PID still works.
        (comm, Some(uid))
    } else {
        (String::new(), None)
    };

    let command_line = macos_proc_args(pid).unwrap_or_else(|| comm.clone());
    UnixProcInfo {
        comm,
        command_line,
        euid,
    }
}

#[cfg(target_os = "macos")]
fn macos_kinfo_proc(pid: libc::pid_t) -> Option<(String, u32)> {
    const KINFO_PROC_SIZE: usize = 648;
    const P_COMM_OFFSET: usize = 243;
    const P_COMM_LEN: usize = 17;
    const CR_UID_OFFSET: usize = 420;

    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid];
    let mut buf = [0u8; KINFO_PROC_SIZE];
    let mut size: libc::size_t = buf.len();
    let res = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            buf.as_mut_ptr().cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if res != 0 || size < KINFO_PROC_SIZE {
        return None;
    }

    let comm_slice = &buf[P_COMM_OFFSET..P_COMM_OFFSET + P_COMM_LEN];
    let comm_end = comm_slice
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(comm_slice.len());
    let comm = String::from_utf8_lossy(&comm_slice[..comm_end]).into_owned();
    let euid = u32::from_ne_bytes(buf[CR_UID_OFFSET..CR_UID_OFFSET + 4].try_into().ok()?);
    Some((comm, euid))
}

#[cfg(target_os = "macos")]
fn macos_proc_args(pid: libc::pid_t) -> Option<String> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    let res = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            std::ptr::null_mut(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if res != 0 || size < 4 {
        return None;
    }
    let mut buf = vec![0u8; size];
    let res = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            buf.as_mut_ptr().cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if res != 0 || size < 4 {
        return None;
    }
    buf.truncate(size);
    let argc = i32::from_ne_bytes(buf[0..4].try_into().ok()?);
    if argc <= 0 {
        return None;
    }
    // Skip executable path, then skip trailing NULs before argv[0]
    let mut idx = 4;
    while idx < buf.len() && buf[idx] != 0 {
        idx += 1;
    }
    while idx < buf.len() && buf[idx] == 0 {
        idx += 1;
    }
    let mut args = Vec::new();
    for _ in 0..argc {
        if idx >= buf.len() {
            break;
        }
        let start = idx;
        while idx < buf.len() && buf[idx] != 0 {
            idx += 1;
        }
        let arg = String::from_utf8_lossy(&buf[start..idx]).into_owned();
        if !arg.is_empty() {
            args.push(arg);
        }
        idx += 1;
    }
    if args.is_empty() {
        None
    } else {
        Some(args.join(" "))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn inspect_unix_process(pid: libc::pid_t) -> UnixProcInfo {
    let base = format!("/proc/{pid}");
    let comm = fs::read_to_string(format!("{base}/comm"))
        .unwrap_or_default()
        .trim()
        .to_string();
    let cmdline_bytes = fs::read(format!("{base}/cmdline")).unwrap_or_default();
    let command_line = cmdline_bytes
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    let euid = fs::read_to_string(format!("{base}/status"))
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with("Uid:"))
                .and_then(|line| line.split_whitespace().nth(2))
                .and_then(|uid| uid.parse::<u32>().ok())
        });
    UnixProcInfo {
        comm,
        command_line,
        euid,
    }
}

pub fn process_cwd(pid: u32) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CStr;
        use std::mem;
        let mut vpi: libc::proc_vnodepathinfo = unsafe { mem::zeroed() };
        let ret = unsafe {
            libc::proc_pidinfo(
                pid as libc::pid_t,
                libc::PROC_PIDVNODEPATHINFO,
                0,
                (&raw mut vpi).cast(),
                mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int,
            )
        };
        if ret == mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int {
            let cstr = unsafe { CStr::from_ptr(vpi.pvi_cdir.vip_path.as_ptr().cast()) };
            let s = cstr.to_string_lossy();
            if !s.is_empty() {
                let p = PathBuf::from(s.as_ref());
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
        None
    }
    #[cfg(target_os = "linux")]
    {
        fs::read_link(format!("/proc/{pid}/cwd"))
            .ok()
            .filter(|p| p.is_dir())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        None
    }
}

pub fn existing_directory(path: Option<&str>) -> PathBuf {
    let mut current = path.map(PathBuf::from);
    while let Some(p) = current {
        if p.is_dir() {
            return p;
        }
        current = p.parent().map(Path::to_path_buf);
    }
    home_dir()
}

pub fn strip_local_host(title: &str) -> String {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    let host = local_hostname();
    if !user.is_empty() && !host.is_empty() {
        let short_host = host.split('.').next().unwrap_or(&host);
        let prefix = format!("{user}@{short_host}:");
        if let Some(rest) = title.strip_prefix(&prefix) {
            return rest.trim_start().to_string();
        }
    }
    title.to_string()
}

fn local_hostname() -> String {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 256];
        if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0 {
            let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            return String::from_utf8_lossy(&buf[..len]).into_owned();
        }
    }
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_default()
}

pub fn untrim_path(title: &str, shell_pid: Option<u32>) -> String {
    if !(title.starts_with(".../") || title.starts_with("~/.../")) {
        return title.to_string();
    }
    let Some(pid) = shell_pid else {
        return title.to_string();
    };
    let Some(cwd) = process_cwd(pid) else {
        return title.to_string();
    };
    format_with_tilde(&cwd)
}

pub fn format_with_tilde(path: &Path) -> String {
    let home = home_dir();
    if path == home {
        return "~".to_string();
    }
    if let Ok(rel) = path.strip_prefix(&home) {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

pub fn shorten_path(title: &str, keep: u8) -> String {
    if keep == 0 {
        return title.to_string();
    }
    if !(title.starts_with('/') || title.starts_with('~')) {
        return title.to_string();
    }
    let expanded = if title == "~" {
        home_dir()
    } else if let Some(rest) = title.strip_prefix("~/") {
        home_dir().join(rest)
    } else {
        PathBuf::from(title)
    };
    if !expanded.is_dir() {
        return title.to_string();
    }
    let folders: Vec<&str> = title.split('/').filter(|part| !part.is_empty()).collect();
    let keep = keep as usize;
    if folders.len() <= keep {
        title.to_string()
    } else {
        folders[folders.len() - keep..].join("/")
    }
}

pub fn installed_shells() -> Vec<(String, String)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(raw) = fs::read_to_string("/etc/shells") else {
            return Vec::new();
        };
        let mut shells = Vec::new();
        let mut seen = HashSet::new();
        for line in raw.lines() {
            let path = line.trim();
            if path.is_empty() || path.starts_with('#') {
                continue;
            }
            let p = Path::new(path);
            let Ok(meta) = fs::metadata(p) else {
                continue;
            };
            if !meta.is_file() || (meta.permissions().mode() & 0o111) == 0 {
                continue;
            }
            let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if matches!(name, "sh" | "rbash" | "nologin" | "false" | "git-shell") {
                continue;
            }
            if seen.insert(name.to_string()) {
                shells.push((path.to_string(), name.to_string()));
            }
        }
        shells
    }
    #[cfg(windows)]
    {
        let mut shells = Vec::new();
        for (path, name) in [
            ("pwsh.exe", "PowerShell 7"),
            ("powershell.exe", "Windows PowerShell"),
            ("cmd.exe", "Command Prompt"),
        ] {
            shells.push((path.to_string(), name.to_string()));
        }
        shells
    }
}

pub fn default_shell() -> String {
    #[cfg(unix)]
    {
        std::env::var("SHELL")
            .ok()
            .filter(|s| !s.is_empty() && Path::new(s).exists())
            .unwrap_or_else(|| {
                if cfg!(target_os = "macos") {
                    "/bin/zsh".to_string()
                } else {
                    "/bin/bash".to_string()
                }
            })
    }
    #[cfg(windows)]
    {
        std::env::var("COMSPEC").unwrap_or_else(|_| "powershell.exe".to_string())
    }
}

pub fn quote_shell_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    #[cfg(windows)]
    {
        format!("\"{}\"", s.replace('"', "\\\""))
    }
    #[cfg(not(windows))]
    {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorten_path_keeps_trailing_folders() {
        let home = home_dir();
        if home.is_dir() {
            assert_eq!(shorten_path("~", 1), "~");
        }
        assert_eq!(shorten_path("vim — /nonexistent", 1), "vim — /nonexistent");
        let tmp = std::env::temp_dir();
        let shortened = shorten_path(&tmp.to_string_lossy(), 1);
        assert!(!shortened.is_empty());
        assert_eq!(
            shorten_path(&tmp.to_string_lossy(), 0),
            tmp.to_string_lossy()
        );
    }

    #[test]
    fn quote_shell_path_escapes_single_quotes() {
        #[cfg(not(windows))]
        assert_eq!(
            quote_shell_path(Path::new("/tmp/it's here")),
            "'/tmp/it'\\''s here'"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_inspects_self_and_root_process() {
        let self_pid = std::process::id() as libc::pid_t;
        let (self_comm, self_uid) = macos_kinfo_proc(self_pid).expect("self kinfo_proc");
        assert!(!self_comm.is_empty());
        assert_eq!(self_uid, unsafe { libc::getuid() });

        let root_info = inspect_unix_process(1);
        assert_eq!(root_info.euid, Some(0));
        assert!(!root_info.comm.is_empty());
    }
}
