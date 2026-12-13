
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PLAYER_CLASS: &str = "LumoraPlayerCtl";
pub const MSG_RELOAD: u32 = 0x8000 + 1;
pub const MSG_QUIT: u32 = 0x8000 + 2;

pub const PLAYER_EXE: &str = "lumora-player.exe";

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Lumora")
}

pub fn videos_dir() -> PathBuf {
    data_dir().join("videos")
}

pub fn thumbs_dir() -> PathBuf {
    data_dir().join("thumbs")
}

fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

fn library_path() -> PathBuf {
    data_dir().join("library.json")
}

pub fn ensure_dirs() {
    let _ = std::fs::create_dir_all(videos_dir());
    let _ = std::fs::create_dir_all(thumbs_dir());
}

fn strip_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum PauseMode {
    #[default]
    Covered,
    Fullscreen,
    Never,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    #[default]
    Cover,
    Contain,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub current: Option<String>,
    pub screens: std::collections::BTreeMap<String, String>,
    pub enabled: bool,
    pub pause_mode: PauseMode,
    pub pause_on_battery: bool,
    pub fit: Fit,
    pub sharpen: bool,
    pub autostart: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            current: None,
            screens: Default::default(),
            enabled: true,
            pause_mode: PauseMode::Covered,
            pause_on_battery: true,
            fit: Fit::Cover,
            sharpen: true,
            autostart: true,
        }
    }
}

impl Config {
    pub fn wallpaper_for(&self, key: &str) -> Option<&str> {
        self.screens.get(key).map(String::as_str).or(self.current.as_deref())
    }

    pub fn uses(&self, id: &str) -> bool {
        self.current.as_deref() == Some(id) || self.screens.values().any(|v| v == id)
    }

    pub fn load() -> Self {
        std::fs::read(config_path())
            .ok()
            .and_then(|b| serde_json::from_slice(strip_bom(&b)).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).expect("config serializes");
        write_atomic(&config_path(), &bytes)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub file: String,
    #[serde(default)]
    pub thumb: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub added: u64,
}

impl Entry {
    pub fn video_path(&self) -> PathBuf {
        videos_dir().join(&self.file)
    }

    pub fn thumb_path(&self) -> Option<PathBuf> {
        self.thumb.as_ref().map(|t| thumbs_dir().join(t))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Library {
    pub entries: Vec<Entry>,
}

impl Library {
    pub fn load() -> Self {
        std::fs::read(library_path())
            .ok()
            .and_then(|b| serde_json::from_slice(strip_bom(&b)).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).expect("library serializes");
        write_atomic(&library_path(), &bytes)
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn has_source(&self, source: &str) -> bool {
        self.entries.iter().any(|e| e.source.as_deref() == Some(source))
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn new_local_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("l{:x}", nanos)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub key: String,
    pub hmon: isize,
    pub rect: [i32; 4],
    pub work: [i32; 4],
    pub primary: bool,
}

impl Display {
    pub fn width(&self) -> i32 {
        self.rect[2] - self.rect[0]
    }

    pub fn height(&self) -> i32 {
        self.rect[3] - self.rect[1]
    }
}

pub fn displays() -> Vec<Display> {
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
    use windows::core::BOOL;

    unsafe extern "system" fn add(hmon: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
        unsafe {
            let out = &mut *(lp.0 as *mut Vec<Display>);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(hmon, &mut info as *mut _ as *mut MONITORINFO).as_bool() {
                let n = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
                let r = info.monitorInfo.rcMonitor;
                let w = info.monitorInfo.rcWork;
                out.push(Display {
                    key: String::from_utf16_lossy(&info.szDevice[..n]),
                    hmon: hmon.0 as isize,
                    rect: [r.left, r.top, r.right, r.bottom],
                    work: [w.left, w.top, w.right, w.bottom],
                    primary: info.monitorInfo.dwFlags & 1 != 0,
                });
            }
            BOOL(1)
        }
    }

    let mut out: Vec<Display> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut out as *mut _ as isize));
    }
    out.sort_by_key(|d| (d.rect[0], d.rect[1]));
    out
}
