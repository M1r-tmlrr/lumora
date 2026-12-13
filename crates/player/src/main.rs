
#![windows_subsystem = "windows"]

mod desktop;
mod engine;
mod scale;
mod watch;

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{Config, Library, MSG_QUIT, MSG_RELOAD, PLAYER_CLASS};
use engine::{Engine, Gpu, WM_APP_ERROR, WM_APP_META};
use windows::Win32::Foundation::{
    COLORREF, CloseHandle, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH, ScreenToClient};
use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_FULL, MFShutdown, MFStartup};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const WALL_CLASS: PCWSTR = w!("LumoraWall");
const TIMER_WATCH: usize = 1;
const TIMER_REBUILD: usize = 2;
const WTS_SESSION_LOCK: usize = 7;
const WTS_SESSION_UNLOCK: usize = 8;
const FRAME_INTERVAL: i64 = 10_000_000 / 120;
const RELEASE_AFTER: Duration = Duration::from_secs(30);

struct Screen {
    hwnd: HWND,
    mon: watch::Monitor,
    out: Option<scale::Output>,
    visible: bool,
    feed: usize,
}

struct Feed {
    video: PathBuf,
    engine: Option<Engine>,
    paused_since: Option<Instant>,
    resume_at: f64,
}

struct App {
    ctl: HWND,
    screens: Vec<Screen>,
    feeds: Vec<Feed>,
    cfg: Config,
    gpu: Option<Gpu>,
    locked: bool,
    taskbar_created: u32,
}

impl App {
    fn rendering(&self) -> bool {
        self.feeds.iter().any(|f| f.engine.as_ref().is_some_and(Engine::is_playing))
    }
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub fn log(msg: &str) {
    use std::io::Write;
    let path = common::data_dir().join("player.log");
    if std::fs::metadata(&path).map(|m| m.len() > 256 * 1024).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {}", common::now_secs(), msg);
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let ctl_class = HSTRING::from(PLAYER_CLASS);
        if let Ok(existing) = FindWindowW(&ctl_class, None) {
            let _ = PostMessageW(Some(existing), MSG_RELOAD, WPARAM(0), LPARAM(0));
            return;
        }

        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_err() {
            log("MFStartup failed");
            return;
        }

        let hinst: HINSTANCE = GetModuleHandleW(None).map(Into::into).unwrap_or_default();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(ctl_proc),
            hInstance: hinst,
            lpszClassName: PCWSTR(ctl_class.as_ptr()),
            ..Default::default()
        });
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wall_proc),
            hInstance: hinst,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: WALL_CLASS,
            ..Default::default()
        });

        let Ok(ctl) = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            &ctl_class,
            w!("Lumora Player"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst),
            None,
        ) else {
            return;
        };

        let Ok(frame_timer) =
            CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
        else {
            log("CreateWaitableTimerExW failed");
            return;
        };

        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = WTSRegisterSessionNotification(ctl, NOTIFY_FOR_THIS_SESSION);
        SetTimer(Some(ctl), TIMER_WATCH, 1000, None);
        let hook: HWINEVENTHOOK = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_MINIMIZEEND,
            None,
            Some(win_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );

        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                ctl,
                screens: Vec::new(),
                feeds: Vec::new(),
                cfg: Config::default(),
                gpu: None,
                locked: false,
                taskbar_created,
            })
        });
        reload();

        run_loop(frame_timer);

        if !hook.is_invalid() {
            let _ = UnhookWinEvent(hook);
        }
        let _ = CloseHandle(frame_timer);
        let app = APP.with(|a| a.borrow_mut().take());
        if let Some(mut app) = app {
            teardown(&mut app);
        }
        let _ = MFShutdown();
        restore_static_wallpaper();
    }
}

fn run_loop(timer: HANDLE) {
    let mut armed = false;
    loop {
        let rendering = with_app(|a| a.rendering()).unwrap_or(false);
        if rendering && !armed {
            arm(timer);
            armed = true;
        }
        let handles = [timer];
        let wait = unsafe {
            MsgWaitForMultipleObjectsEx(
                if armed { Some(&handles) } else { None },
                INFINITE,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        if armed && wait == WAIT_OBJECT_0 {
            armed = false;
            with_app(render);
            continue;
        }
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

fn arm(timer: HANDLE) {
    let due = -FRAME_INTERVAL;
    unsafe {
        let _ = SetWaitableTimer(timer, &due, 0, None, None, false);
    }
}

fn render(app: &mut App) {
    let fit = app.cfg.fit;
    let sharpness = if app.cfg.sharpen { 0.6 } else { 0.0 };
    let Some(gpu) = app.gpu.as_ref() else { return };
    let mut failed = false;
    for (i, feed) in app.feeds.iter_mut().enumerate() {
        let Some(engine) = feed.engine.as_mut() else { continue };
        if !engine.is_playing() {
            continue;
        }
        match engine.tick(gpu) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(e) => {
                log(&format!("frame transfer failed: {e:?}"));
                failed = true;
                continue;
            }
        }
        for s in app.screens.iter().filter(|s| s.feed == i && s.visible) {
            if let Some(out) = &s.out {
                if let Err(e) = engine.draw(gpu, out, fit, sharpness) {
                    log(&format!("draw failed: {e:?}"));
                    failed = true;
                }
            }
        }
    }
    if failed {
        app.gpu = None;
        schedule_rebuild(app.ctl, 1000);
    }
}

fn video_for(cfg: &Config, lib: &Library, key: &str) -> Option<PathBuf> {
    let path = lib.get(cfg.wallpaper_for(key)?)?.video_path();
    path.exists().then_some(path)
}

fn reload() {
    let keep = with_app(|app| {
        app.cfg = Config::load();
        let lib = Library::load();
        let any = common::displays().iter().any(|d| video_for(&app.cfg, &lib, &d.key).is_some());
        if !app.cfg.enabled || !any {
            return false;
        }
        rebuild(app);
        true
    });
    if keep == Some(false) {
        unsafe { PostQuitMessage(0) };
    }
}

fn teardown(app: &mut App) {
    app.feeds.clear();
    for s in app.screens.drain(..) {
        drop(s.out);
        unsafe {
            let _ = DestroyWindow(s.hwnd);
        }
    }
}

fn rebuild(app: &mut App) {
    teardown(app);
    let Some(host) = desktop::find_host() else {
        log("no desktop host");
        return;
    };
    if app.gpu.is_none() {
        match Gpu::new() {
            Ok(g) => app.gpu = Some(g),
            Err(e) => {
                log(&format!("gpu failed: {e:?}"));
                return;
            }
        }
    }
    let lib = Library::load();

    for d in common::displays() {
        let Some(video) = video_for(&app.cfg, &lib, &d.key) else { continue };
        let feed = match app.feeds.iter().position(|f| f.video == video) {
            Some(i) => i,
            None => {
                app.feeds.push(Feed { video, engine: None, paused_since: None, resume_at: 0.0 });
                app.feeds.len() - 1
            }
        };
        let (width, height) = (d.width() as u32, d.height() as u32);
        let Some(hwnd) = attach_window(&host, d.rect[0], d.rect[1], width, height) else { continue };
        let gpu = app.gpu.as_ref().expect("gpu was just created");
        let out = match gpu.output(hwnd, width, height) {
            Ok(c) => Some(c),
            Err(e) => {
                log(&format!("output failed: {e:?}"));
                None
            }
        };
        app.screens.push(Screen { hwnd, mon: (&d).into(), out, visible: true, feed });
    }

    for i in 0..app.feeds.len() {
        start_engine(app, i);
    }
    log(&format!("{} screens, {} videos", app.screens.len(), app.feeds.len()));
    evaluate(app);
}

fn start_engine(app: &mut App, i: usize) {
    let Some(gpu) = app.gpu.as_ref() else { return };
    let feed = &mut app.feeds[i];
    match Engine::new(app.ctl, i, &feed.video, gpu, feed.resume_at) {
        Ok(e) => feed.engine = Some(e),
        Err(e) => log(&format!("engine failed: {e:?}")),
    }
}

fn release_if_idle(app: &mut App) {
    for (i, feed) in app.feeds.iter_mut().enumerate() {
        if feed.engine.is_some() && feed.paused_since.is_some_and(|t| t.elapsed() > RELEASE_AFTER) {
            feed.resume_at = feed.engine.as_ref().map(Engine::time).unwrap_or(0.0);
            feed.engine = None;
            log(&format!("video {i}: decoder released"));
        }
    }
}

fn keep_below_icons(app: &App) {
    unsafe {
        let Ok(progman) = FindWindowW(w!("Progman"), None) else { return };
        let Ok(defview) = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None) else { return };
        let ours: Vec<HWND> = app.screens.iter().map(|s| s.hwnd).collect();
        if ours.is_empty() || ours.iter().any(|h| GetParent(*h).ok() != Some(progman)) {
            return;
        }
        let mut seen = 0;
        let mut next = GetWindow(defview, GW_HWNDNEXT).ok();
        while let Some(h) = next {
            if !ours.contains(&h) {
                break;
            }
            seen += 1;
            next = GetWindow(h, GW_HWNDNEXT).ok();
        }
        if seen == ours.len() {
            return;
        }
        for h in ours.iter().rev() {
            let _ = SetWindowPos(*h, Some(defview), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        log("wallpaper was under Explorer's layer -> moved back below the icons");
    }
}

fn attach_window(host: &desktop::Host, x: i32, y: i32, width: u32, height: u32) -> Option<HWND> {
    unsafe {
        let hwnd = match CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            WALL_CLASS,
            w!("Lumora"),
            WS_POPUP,
            x,
            y,
            width as i32,
            height as i32,
            None,
            None,
            GetModuleHandleW(None).ok().map(Into::into),
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                log(&format!("CreateWindowExW failed: {e:?}"));
                return None;
            }
        };
        SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN).0 as isize);
        if host.defview.is_some() {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (WS_EX_NOACTIVATE | WS_EX_LAYERED).0 as isize);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        }
        if let Err(e) = SetParent(hwnd, Some(host.parent)) {
            log(&format!("SetParent failed: {e:?}"));
        }
        let mut origin = POINT { x, y };
        let _ = ScreenToClient(host.parent, &mut origin);
        let _ = SetWindowPos(
            hwnd,
            Some(host.defview.unwrap_or(HWND_BOTTOM)),
            origin.x,
            origin.y,
            width as i32,
            height as i32,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        );
        Some(hwnd)
    }
}

fn evaluate(app: &mut App) {
    let global = app.locked || watch::global_pause(app.cfg.pause_mode, app.cfg.pause_on_battery);
    let mons: Vec<watch::Monitor> = app.screens.iter().map(|s| s.mon).collect();
    let covered = if global { vec![true; mons.len()] } else { watch::covered(&mons, app.cfg.pause_mode) };
    for (i, (s, cov)) in app.screens.iter_mut().zip(&covered).enumerate() {
        if s.visible == *cov {
            log(&format!("screen {i}: {}", if *cov { "paused" } else { "playing" }));
        }
        s.visible = !cov;
    }

    let mut restart = Vec::new();
    for (i, feed) in app.feeds.iter_mut().enumerate() {
        let any = app.screens.iter().any(|s| s.feed == i && s.visible);
        if any {
            feed.paused_since = None;
            if feed.engine.is_none() {
                restart.push(i);
            }
        } else if feed.paused_since.is_none() {
            feed.paused_since = Some(Instant::now());
        }
        if let Some(e) = feed.engine.as_mut() {
            e.set_playing(any);
        }
    }
    for i in restart {
        start_engine(app, i);
        log(&format!("video {i}: decoder restarted"));
    }

    let any = app.screens.iter().any(|s| s.visible);
    let title = if any { w!("Lumora Player|playing") } else { w!("Lumora Player|paused") };
    unsafe {
        let _ = SetWindowTextW(app.ctl, title);
    }
}

fn schedule_rebuild(hwnd: HWND, ms: u32) {
    unsafe {
        SetTimer(Some(hwnd), TIMER_REBUILD, ms, None);
    }
}

unsafe extern "system" fn ctl_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            MSG_RELOAD => {
                reload();
                LRESULT(0)
            }
            MSG_QUIT => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            WM_APP_META => {
                with_app(|app| {
                    if let Some(e) = app.feeds.get_mut(wp.0).and_then(|f| f.engine.as_mut()) {
                        e.on_metadata();
                    }
                });
                LRESULT(0)
            }
            WM_APP_ERROR => {
                log(&format!("video {}: media engine reported an error", wp.0));
                LRESULT(0)
            }
            WM_TIMER if wp.0 == TIMER_WATCH => {
                let lost = with_app(|app| app.screens.iter().any(|s| !IsWindow(Some(s.hwnd)).as_bool()));
                if lost == Some(true) {
                    schedule_rebuild(hwnd, 500);
                } else {
                    with_app(|app| {
                        keep_below_icons(app);
                        evaluate(app);
                        release_if_idle(app);
                    });
                }
                LRESULT(0)
            }
            WM_TIMER if wp.0 == TIMER_REBUILD => {
                let _ = KillTimer(Some(hwnd), TIMER_REBUILD);
                with_app(rebuild);
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                schedule_rebuild(hwnd, 1000);
                LRESULT(0)
            }
            WM_WTSSESSION_CHANGE => {
                if wp.0 == WTS_SESSION_LOCK || wp.0 == WTS_SESSION_UNLOCK {
                    with_app(|app| {
                        app.locked = wp.0 == WTS_SESSION_LOCK;
                        evaluate(app);
                    });
                }
                LRESULT(0)
            }
            _ => {
                let tb = with_app(|app| app.taskbar_created).unwrap_or(0);
                if tb != 0 && msg == tb {
                    schedule_rebuild(hwnd, 1500);
                    return LRESULT(0);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
    }
}

unsafe extern "system" fn wall_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

unsafe extern "system" fn win_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    with_app(evaluate);
}

fn restore_static_wallpaper() {
    unsafe {
        let mut buf = [0u16; 520];
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let _ = SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                Some(buf.as_mut_ptr() as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
    }
}
