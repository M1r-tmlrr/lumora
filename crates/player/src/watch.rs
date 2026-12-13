
use common::{Display, PauseMode};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    HMONITOR, MONITOR_DEFAULTTONULL, MonitorFromWindow,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, IsIconic,
    IsWindowVisible, IsZoomed, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use windows::core::BOOL;

#[derive(Clone, Copy)]
pub struct Monitor {
    pub hmon: HMONITOR,
    pub rect: RECT,
    pub work: RECT,
}

impl From<&Display> for Monitor {
    fn from(d: &Display) -> Self {
        let r = |a: [i32; 4]| RECT { left: a[0], top: a[1], right: a[2], bottom: a[3] };
        Self { hmon: HMONITOR(d.hmon as *mut _), rect: r(d.rect), work: r(d.work) }
    }
}

pub fn global_pause(mode: PauseMode, pause_on_battery: bool) -> bool {
    unsafe {
        if pause_on_battery {
            let mut ps = SYSTEM_POWER_STATUS::default();
            if GetSystemPowerStatus(&mut ps).is_ok() && ps.ACLineStatus == 0 {
                return true;
            }
        }
        if mode != PauseMode::Never {
            if let Ok(state) = SHQueryUserNotificationState() {
                if state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE || state == QUNS_BUSY {
                    return true;
                }
            }
        }
    }
    false
}

struct Scan<'a> {
    mons: &'a [Monitor],
    mode: PauseMode,
    fg: HWND,
    covered: Vec<bool>,
}

pub fn covered(mons: &[Monitor], mode: PauseMode) -> Vec<bool> {
    let mut scan = Scan { mons, mode, fg: unsafe { GetForegroundWindow() }, covered: vec![false; mons.len()] };
    if mode != PauseMode::Never {
        unsafe {
            let _ = EnumWindows(Some(check_window), LPARAM(&mut scan as *mut _ as isize));
        }
    }
    scan.covered
}

fn contains(outer: &RECT, inner: &RECT) -> bool {
    outer.left <= inner.left && outer.top <= inner.top && outer.right >= inner.right && outer.bottom >= inner.bottom
}

const SKIP_CLASSES: [&str; 6] =
    ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "LumoraWall", "LumoraPlayerCtl"];

unsafe extern "system" fn check_window(hwnd: HWND, lp: LPARAM) -> BOOL {
    unsafe {
        let scan = &mut *(lp.0 as *mut Scan);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) != 0 {
            return BOOL(1);
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4).is_ok() && cloaked != 0 {
            return BOOL(1);
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut buf) as usize;
        let class = String::from_utf16_lossy(&buf[..n]);
        if SKIP_CLASSES.contains(&class.as_str()) {
            return BOOL(1);
        }
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
        let Some(i) = scan.mons.iter().position(|m| m.hmon == hmon) else {
            return BOOL(1);
        };
        let mut rc = RECT::default();
        if GetWindowRect(hwnd, &mut rc).is_err() {
            return BOOL(1);
        }
        let mon = scan.mons[i];
        let hit = match scan.mode {
            PauseMode::Covered => IsZoomed(hwnd).as_bool() || contains(&rc, &mon.work),
            PauseMode::Fullscreen => hwnd == scan.fg && contains(&rc, &mon.rect),
            PauseMode::Never => false,
        };
        if hit {
            scan.covered[i] = true;
        }
        BOOL(1)
    }
}
