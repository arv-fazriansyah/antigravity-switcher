use std::path::{Path, PathBuf};

use crate::error::{Result, SwitchError};

pub trait ProcessManager: Send + Sync {
    fn is_desktop_running(&self) -> bool;
    /// Gracefully closes running Antigravity Desktop processes, falling back to terminate if needed.
    /// Returns the number of processes found and closed.
    fn close_desktop(&self) -> Result<usize>;
    fn launch_desktop(&self, custom_path: Option<&str>) -> Result<()>;
    fn resolve_desktop_exe(&self, custom_path: Option<&str>) -> Option<PathBuf>;
}

#[derive(Debug, Default, Clone)]
pub struct WindowsProcessManager;

impl WindowsProcessManager {
    pub fn default_desktop_exe_path() -> Option<PathBuf> {
        let local_app_data = std::env::var_os("LOCALAPPDATA")?;
        let candidate = PathBuf::from(local_app_data)
            .join("Programs")
            .join("antigravity")
            .join("Antigravity.exe");
        if candidate.exists() {
            Some(candidate)
        } else {
            None
        }
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::collections::HashSet;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::thread;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, INVALID_HANDLE_VALUE, LPARAM};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, TerminateProcess, WaitForSingleObject, CREATE_NEW_PROCESS_GROUP,
        DETACHED_PROCESS, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
    };

    fn find_antigravity_pids() -> Vec<u32> {
        let mut pids = Vec::new();
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return pids;
        }

        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        let mut ok = unsafe { Process32FirstW(snapshot, &mut entry) };
        while ok != 0 {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if name.eq_ignore_ascii_case("antigravity.exe") {
                pids.push(entry.th32ProcessID);
            }
            ok = unsafe { Process32NextW(snapshot, &mut entry) };
        }

        unsafe {
            CloseHandle(snapshot);
        }
        pids
    }

    unsafe extern "system" fn enum_close_callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let pids = &*(lparam as *const HashSet<u32>);
        let mut window_pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut window_pid);
        if pids.contains(&window_pid) {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
        1
    }

    fn send_wm_close(pids: &[u32]) {
        let pid_set: HashSet<u32> = pids.iter().copied().collect();
        unsafe {
            EnumWindows(
                Some(enum_close_callback),
                (&pid_set as *const HashSet<u32>) as LPARAM,
            );
        }
    }

    fn force_terminate_pids(pids: &[u32]) {
        for &pid in pids {
            unsafe {
                let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
                if !handle.is_null() {
                    TerminateProcess(handle, 0);
                    WaitForSingleObject(handle, 3000);
                    CloseHandle(handle);
                }
            }
        }
    }

    impl ProcessManager for WindowsProcessManager {
        fn is_desktop_running(&self) -> bool {
            !find_antigravity_pids().is_empty()
        }

        fn close_desktop(&self) -> Result<usize> {
            let initial_pids = find_antigravity_pids();
            if initial_pids.is_empty() {
                return Ok(0);
            }
            let count = initial_pids.len();

            // Step 1: Graceful WM_CLOSE
            send_wm_close(&initial_pids);
            let deadline = Instant::now() + Duration::from_millis(3500);
            while Instant::now() < deadline {
                if find_antigravity_pids().is_empty() {
                    // Brief pause so OS releases file handles cleanly
                    thread::sleep(Duration::from_millis(250));
                    return Ok(count);
                }
                thread::sleep(Duration::from_millis(150));
            }

            // Step 2: Force-terminate remaining Electron processes
            let remaining = find_antigravity_pids();
            if !remaining.is_empty() {
                force_terminate_pids(&remaining);
                thread::sleep(Duration::from_millis(300));
            }

            Ok(count)
        }

        fn launch_desktop(&self, custom_path: Option<&str>) -> Result<()> {
            let exe = self.resolve_desktop_exe(custom_path).ok_or_else(|| {
                SwitchError::DesktopExecutableNotFound(
                    custom_path
                        .unwrap_or("%LOCALAPPDATA%\\Programs\\antigravity\\Antigravity.exe")
                        .to_string(),
                )
            })?;

            Command::new(&exe)
                .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
                .spawn()
                .map_err(|e| {
                    SwitchError::ProcessError(format!(
                        "Gagal menjalankan '{}': {}",
                        exe.display(),
                        e
                    ))
                })?;

            Ok(())
        }

        fn resolve_desktop_exe(&self, custom_path: Option<&str>) -> Option<PathBuf> {
            if let Some(p) = custom_path {
                let trimmed = p.trim();
                if !trimmed.is_empty() {
                    let path = Path::new(trimmed);
                    if path.exists() {
                        return Some(path.to_path_buf());
                    }
                }
            }
            Self::default_desktop_exe_path()
        }
    }
}
