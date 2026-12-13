
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, LazyLock, Mutex};

use common::Entry;
use regex::Regex;

const SITE: &str = "https://motionbgs.com";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Lumora/0.1";

#[derive(Clone, Debug)]
pub struct Item {
    pub id: u32,
    pub title: String,
    pub thumb_url: String,
    pub uhd: bool,
}

impl Item {
    pub fn source(&self) -> String {
        format!("motionbgs:{}", self.id)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Feed {
    Popular,
    Tag(&'static str),
    Search(String),
}

pub const CATEGORIES: [(&str, Feed); 7] = [
    ("Yeni", Feed::Popular),
    ("Anime", Feed::Tag("anime")),
    ("Doğa", Feed::Tag("nature")),
    ("Uzay", Feed::Tag("space")),
    ("Oyun", Feed::Tag("games")),
    ("Araba", Feed::Tag("car")),
    ("Film & Dizi", Feed::Tag("tv")),
];

fn feed_url(feed: &Feed, page: u32) -> String {
    match (feed, page) {
        (Feed::Popular, 1) => format!("{SITE}/"),
        (Feed::Popular, n) => format!("{SITE}/{n}/"),
        (Feed::Tag(t), 1) => format!("{SITE}/tag:{t}/"),
        (Feed::Tag(t), n) => format!("{SITE}/tag:{t}/{n}/"),
        (Feed::Search(q), _) => format!("{SITE}/search?q={}", encode(q)),
    }
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

static CARD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<a title="([^"]+?) live wallpaper" href=/[a-z0-9-]+\s*>(.*?)</a"#).unwrap());
static IMG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"src=/i/c/\d+x\d+/media/(\d+)/([^ >"]+?\.jpg)"#).unwrap());
static FRM_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"class=frm>\s*(4K|HD)").unwrap());

fn parse(html: &str) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for cap in CARD_RE.captures_iter(html) {
        let body = &cap[2];
        let Some(img) = IMG_RE.captures(body) else { continue };
        let Ok(id) = img[1].parse::<u32>() else { continue };
        if out.iter().any(|i| i.id == id) {
            continue;
        }
        let uhd = FRM_RE.captures(body).map(|c| &c[1] == "4K").unwrap_or(false);
        out.push(Item {
            id,
            title: html_unescape(&cap[1]),
            thumb_url: format!("{SITE}/i/c/546x308/media/{id}/{}", &img[2]),
            uhd,
        });
    }
    out
}

fn html_unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&#39;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">")
}

fn get(url: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    ureq::get(url).header("User-Agent", UA).call().map_err(|e| e.to_string())
}

fn fetch(url: &str) -> Result<Vec<Item>, String> {
    let mut resp = get(url)?;
    let html = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    Ok(parse(&html))
}

pub struct Discover {
    pub feed: Feed,
    pub query: String,
    pub items: Vec<Item>,
    pub page: u32,
    pub loading: bool,
    pub error: Option<String>,
    pub has_more: bool,
    rx: Option<Receiver<(u64, Result<Vec<Item>, String>)>>,
    generation: u64,
    pub started: bool,
}

impl Default for Discover {
    fn default() -> Self {
        Self {
            feed: Feed::Popular,
            query: String::new(),
            items: Vec::new(),
            page: 1,
            loading: false,
            error: None,
            has_more: true,
            rx: None,
            generation: 0,
            started: false,
        }
    }
}

impl Discover {
    pub fn open(&mut self, feed: Feed, ctx: &eframe::egui::Context) {
        self.feed = feed;
        self.items.clear();
        self.page = 1;
        self.has_more = true;
        self.load(ctx);
    }

    pub fn load_more(&mut self, ctx: &eframe::egui::Context) {
        if self.loading || !self.has_more {
            return;
        }
        self.page += 1;
        self.load(ctx);
    }

    fn load(&mut self, ctx: &eframe::egui::Context) {
        self.started = true;
        self.loading = true;
        self.error = None;
        self.generation += 1;
        let generation = self.generation;
        let url = feed_url(&self.feed, self.page);
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send((generation, fetch(&url)));
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        let Ok((generation, result)) = rx.try_recv() else { return };
        self.rx = None;
        if generation != self.generation {
            return;
        }
        self.loading = false;
        match result {
            Ok(items) => {
                let before = self.items.len();
                for it in items {
                    if !self.items.iter().any(|x| x.id == it.id) {
                        self.items.push(it);
                    }
                }
                let searching = matches!(self.feed, Feed::Search(_));
                self.has_more = !searching && self.items.len() > before;
            }
            Err(e) => self.error = Some(e),
        }
    }
}

pub enum DlState {
    Running(f32),
    Done(Entry),
    Failed(String),
}

#[derive(Default, Clone)]
pub struct Downloads {
    pub jobs: Arc<Mutex<HashMap<u32, DlState>>>,
}

impl Downloads {
    pub fn progress(&self, id: u32) -> Option<f32> {
        match self.jobs.lock().unwrap().get(&id) {
            Some(DlState::Running(p)) => Some(*p),
            _ => None,
        }
    }

    pub fn start(&self, item: &Item, ctx: &eframe::egui::Context) {
        {
            let mut jobs = self.jobs.lock().unwrap();
            if matches!(jobs.get(&item.id), Some(DlState::Running(_))) {
                return;
            }
            jobs.insert(item.id, DlState::Running(0.0));
        }
        let jobs = self.jobs.clone();
        let item = item.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = download(&item, |p| {
                jobs.lock().unwrap().insert(item.id, DlState::Running(p));
                ctx.request_repaint();
            });
            let state = match result {
                Ok(entry) => DlState::Done(entry),
                Err(e) => DlState::Failed(e),
            };
            jobs.lock().unwrap().insert(item.id, state);
            ctx.request_repaint();
        });
    }

    pub fn take_finished(&self) -> Vec<Result<Entry, String>> {
        let mut jobs = self.jobs.lock().unwrap();
        let done: Vec<u32> =
            jobs.iter().filter(|(_, s)| !matches!(s, DlState::Running(_))).map(|(id, _)| *id).collect();
        done.into_iter()
            .filter_map(|id| match jobs.remove(&id) {
                Some(DlState::Done(e)) => Some(Ok(e)),
                Some(DlState::Failed(e)) => Some(Err(e)),
                _ => None,
            })
            .collect()
    }
}

fn download(item: &Item, mut progress: impl FnMut(f32)) -> Result<Entry, String> {
    common::ensure_dirs();
    let file = format!("mb-{}.mp4", item.id);
    let dest = common::videos_dir().join(&file);
    let part = dest.with_extension("part");

    let mut resp = if item.uhd { get(&format!("{SITE}/dl/4k/{}/", item.id)) } else { Err(String::new()) }
        .or_else(|_| get(&format!("{SITE}/dl/hd/{}/", item.id)))?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let mut reader = resp.body_mut().with_config().limit(u64::MAX).reader();
    let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = 0u64;
    let mut last_report = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as u64;
        if total > 0 && got - last_report > 512 * 1024 {
            last_report = got;
            progress(got as f32 / total as f32);
        }
    }
    drop(out);
    if total > 0 && got < total {
        let _ = std::fs::remove_file(&part);
        return Err("indirme yarıda kaldı".into());
    }
    std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;

    let thumb = format!("mb-{}.jpg", item.id);
    let thumb_ok = get(&item.thumb_url)
        .and_then(|mut r| r.body_mut().read_to_vec().map_err(|e| e.to_string()))
        .and_then(|bytes| std::fs::write(common::thumbs_dir().join(&thumb), bytes).map_err(|e| e.to_string()))
        .is_ok();

    Ok(Entry {
        id: format!("mb-{}", item.id),
        title: item.title.clone(),
        file,
        thumb: thumb_ok.then_some(thumb),
        source: Some(item.source()),
        added: common::now_secs(),
    })
}
