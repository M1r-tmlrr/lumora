
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, SMTO_NORMAL, SendMessageTimeoutW,
};
use windows::core::{BOOL, w};

pub struct Host {
    pub parent: HWND,
    pub defview: Option<HWND>,
}

pub fn find_host() -> Option<Host> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), None).ok()?;
        let mut res = 0usize;
        let _ = SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(0x1), SMTO_NORMAL, 1000, Some(&mut res));
        let _ = SendMessageTimeoutW(progman, 0x052C, WPARAM(0), LPARAM(0), SMTO_NORMAL, 1000, Some(&mut res));

        let defview = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None).ok();
        let inner_worker = FindWindowExW(Some(progman), None, w!("WorkerW"), None).ok();
        if let (Some(defview), Some(_)) = (defview, inner_worker) {
            return Some(Host { parent: progman, defview: Some(defview) });
        }

        let mut worker = HWND::default();
        let _ = EnumWindows(Some(find_worker), LPARAM(&mut worker as *mut HWND as isize));
        if !worker.is_invalid() {
            return Some(Host { parent: worker, defview: None });
        }

        Some(Host { parent: progman, defview })
    }
}

unsafe extern "system" fn find_worker(hwnd: HWND, lp: LPARAM) -> BOOL {
    unsafe {
        if FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), None).is_ok() {
            if let Ok(worker) = FindWindowExW(None, Some(hwnd), w!("WorkerW"), None) {
                *(lp.0 as *mut HWND) = worker;
                return BOOL(0);
            }
        }
        BOOL(1)
    }
}
