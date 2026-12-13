
use std::path::PathBuf;
use std::time::Instant;

use common::{MSG_QUIT, MSG_RELOAD, PLAYER_CLASS, PLAYER_EXE};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM, WPARAM};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2};
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowTextW, GetWindowThreadProcessId, PostMessageW};
use windows::core::HSTRING;

fn find() -> Option<HWND> {
    unsafe { FindWindowW(&HSTRING::from(PLAYER_CLASS), None).ok() }
}

pub fn exe_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(PLAYER_EXE)))
        .unwrap_or_else(|| PathBuf::from(PLAYER_EXE))
}

pub fn apply() {
    match find() {
        Some(h) => unsafe {
            let _ = PostMessageW(Some(h), MSG_RELOAD, WPARAM(0), LPARAM(0));
        },
        None => {
            let _ = std::process::Command::new(exe_path()).spawn();
        }
    }
}

pub fn stop() {
    if let Some(h) = find() {
        unsafe {
            let _ = PostMessageW(Some(h), MSG_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Usage {
    pub running: bool,
    pub paused: bool,
    pub memory_mb: f32,
    pub cpu_percent: f32,
}

#[derive(Default)]
pub struct Monitor {
    last: Option<(u32, u64, Instant)>,
    pub usage: Usage,
}

fn ft(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}

impl Monitor {
    pub fn refresh(&mut self) {
        let Some(hwnd) = find() else {
            self.usage = Usage::default();
            self.last = None;
            return;
        };
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                self.usage = Usage { running: true, ..Default::default() };
                return;
            };
            let mut mem = PROCESS_MEMORY_COUNTERS_EX2 {
                cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
                ..Default::default()
            };
            let mem_mb = if GetProcessMemoryInfo(h, &mut mem as *mut _ as *mut PROCESS_MEMORY_COUNTERS, mem.cb).is_ok() {
                mem.PrivateWorkingSetSize as f32 / (1024.0 * 1024.0)
            } else {
                0.0
            };
            let (mut c, mut e, mut k, mut u) = Default::default();
            let busy = if GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok() { ft(k) + ft(u) } else { 0 };
            let _ = CloseHandle(h);

            let now = Instant::now();
            let cpu = match self.last {
                Some((p, prev, t)) if p == pid => {
                    let wall = now.duration_since(t).as_secs_f64() * 10_000_000.0;
                    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
                    if wall > 0.0 { ((busy.saturating_sub(prev)) as f64 / wall / cores * 100.0) as f32 } else { 0.0 }
                }
                _ => 0.0,
            };
            self.last = Some((pid, busy, now));
            let mut title = [0u16; 64];
            let n = GetWindowTextW(hwnd, &mut title) as usize;
            let paused = String::from_utf16_lossy(&title[..n]).ends_with("|paused");
            self.usage = Usage { running: true, paused, memory_mb: mem_mb, cpu_percent: cpu };
        }
    }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn set_autostart(on: bool) {
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    if let Ok((key, _)) = hkcu.create_subkey(RUN_KEY) {
        if on {
            let _ = key.set_value("Lumora", &format!("\"{}\"", exe_path().display()));
        } else {
            let _ = key.delete_value("Lumora");
        }
    }
}
