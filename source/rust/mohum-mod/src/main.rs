#![windows_subsystem = "windows"]
//! 모험냥이 스캐너·네비 모듈의 상주 sidecar (DHO Navigator 2.2.3+, ndjson-v1).
//! 화면만 읽는다: 게임 파일·메모리를 건드리지 않고 키·마우스도 보내지 않는다. 인터넷에는 퀘스트 스캐너의 기록만, 자동전송을 켜 두었을 때 올린다.
//!
//! - 스캐너: mohum-scan 의 읽기·게임 화면 안내를 그대로. 게임이 맨 앞 창일 때 필요한 칸만 복사한다.
//! - 네비: mohum-nav 의 읽기를 그대로. 시세 모듈·감지기·네비가 이미 배 위치를 읽고 있으면 쉰다.
//! - 퀘스트 스캐너: mohum-quest 의 읽기를 그대로 (quest.rs). 바다에서는 쉰다.
//! - 읽는 창은 Navigator 가 알려 준 게임 창뿐이다 (`target` 줄의 clients).
#[path = "../../mohum-scan/src/atlas.rs"]
mod atlas;
mod book;
#[path = "../../mohum-scan/src/cats.rs"]
mod cats;
#[path = "../../mohum-scan/src/grab.rs"]
mod grab;
#[path = "../../mohum-scan/src/guide.rs"]
mod guide;
mod helm;
#[path = "../../mohum-scan/src/hud.rs"]
mod hud;
#[path = "../../mohum-scan/src/link.rs"]
mod link;
#[path = "../../crates/gamji/src/nav.rs"]
mod nav;
#[path = "../../mohum-nav/src/read.rs"]
mod navread;
mod quest;
#[path = "../../mohum-scan/src/read.rs"]
mod read;
#[path = "../../mohum-scan/src/scan.rs"]
mod scan;

use capture::Hwnd;
use scan::save_miss;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, FindWindowW, GetMessageW, MSG, TranslateMessage};
use windows::core::w;

/// module/manifest.json 의 version 과 같아야 한다 (시험이 확인)
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const SITE: &str = "https://mohum-dho.web.app/";

/// 기록과 못 읽은 이름은 Navigator 가 준 데이터 폴더에
fn beside(name: &str) -> PathBuf {
    std::env::var_os("DHO_SIDECAR_DATA_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join(name)
}

pub fn log(msg: &str) {
    let f = beside("mohum-log.txt");
    if std::fs::metadata(&f).is_ok_and(|m| m.len() > 1_000_000) {
        let _ = std::fs::remove_file(&f);
    }
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) + 9 * 3600; // 한국 시각
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
        let _ = writeln!(f, "{:02}:{:02}:{:02} {msg}", t / 3600 % 24, t / 60 % 60, t % 60);
    }
}

/// Navigator 로 한 줄. 받는 쪽이 없어졌으면 끝낸다
fn send(v: &Value) {
    static OUT: Mutex<()> = Mutex::new(());
    let _g = OUT.lock().unwrap();
    let mut o = std::io::stdout().lock();
    if o.write_all(format!("{v}\n").as_bytes()).and_then(|_| o.flush()).is_err() {
        std::process::exit(0);
    }
}

fn emit(data: Value) {
    send(&json!({ "t": "emit", "target": null, "data": data }));
}

/// 지금 켜고 끈 것과 읽어도 되는 게임 창
#[derive(Default)]
struct Ctl {
    /// Navigator 가 알려 준 게임 창 (최소화한 창은 뺀다)
    wins: Mutex<Vec<Hwnd>>,
    /// 모듈 전체
    all: AtomicBool,
    scan: AtomicBool,
    nav: AtomicBool,
    quest: AtomicBool,
    /// 퀘스트 스캐너 exe 가 켜져 있다
    quest_exe: AtomicBool,
    /// 모험냥이 스캐너 exe 가 켜져 있다
    exe: AtomicBool,
    /// 이미 배 위치를 읽고 있는 프로그램
    other: Mutex<Option<String>>,
}

impl Ctl {
    fn scan_wins(&self) -> Vec<Hwnd> {
        if self.scan.load(Ordering::SeqCst) && !self.exe.load(Ordering::SeqCst) { self.wins.lock().unwrap().clone() } else { vec![] }
    }

    fn nav_wins(&self) -> Vec<Hwnd> {
        if self.nav.load(Ordering::SeqCst) && self.other.lock().unwrap().is_none() { self.wins.lock().unwrap().clone() } else { vec![] }
    }

    fn quest_on(&self) -> bool {
        self.quest.load(Ordering::SeqCst) && !self.quest_exe.load(Ordering::SeqCst)
    }

    fn quest_wins(&self) -> Vec<Hwnd> {
        if self.quest_on() { self.wins.lock().unwrap().clone() } else { vec![] }
    }

    /// {off, scanOff, navOff, questOff, questSendOff, questHudOff}: 패널의 스위치들
    fn set(&self, v: &Value, hub: &link::Hub) {
        let is = |k: &str| v[k].as_bool() == Some(true);
        self.all.store(!is("off"), Ordering::SeqCst);
        self.nav.store(!is("off") && !is("navOff"), Ordering::SeqCst);
        self.scan.store(!is("off") && !is("scanOff"), Ordering::SeqCst);
        self.quest.store(!is("off") && !is("questOff"), Ordering::SeqCst);
        quest::set(!is("questHudOff"), !is("questSendOff"));
        self.tell(hub);
    }

    /// 스캐너를 꺼도 읽어 둔 것을 등록하도록 웹과는 이어 둔다. 모듈을 끄거나 스캐너 exe 가 켜져 있으면 끊는다
    fn tell(&self, hub: &link::Hub) {
        hub.set_rest(!self.scan.load(Ordering::SeqCst));
        hub.set_on(self.all.load(Ordering::SeqCst) && !self.exe.load(Ordering::SeqCst));
    }
}

/// `target` 줄의 게임 창들. clients 가 없으면 hud·survey 만
fn windows_of(line: &Value) -> Vec<Hwnd> {
    let hw = |v: &Value| v["hwnd"].as_str().and_then(|s| Hwnd::from_str_radix(s.trim_start_matches("0x"), 16).ok());
    let mut l: Vec<Hwnd> = match line["clients"].as_array() {
        Some(c) => c.iter().filter(|c| c["minimized"].as_bool() != Some(true)).filter_map(hw).collect(),
        None => ["hud", "survey"].iter().filter_map(|r| hw(&line[*r])).collect(),
    };
    l.dedup();
    l
}

fn dial(port: u16) -> Option<TcpStream> {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(200)).ok()
}

/// 그 자리에서 배 위치를 내주는 프로그램의 이름. 네비가 아니면 None
fn nav_name(port: u16) -> Option<String> {
    let mut s = dial(port)?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
    s.write_all(b"GET /api/nav HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").ok()?;
    let (mut b, mut got) = ([0u8; 4096], vec![]);
    let data = loop {
        let n = s.read(&mut b).unwrap_or(0);
        got.extend_from_slice(&b[..n]);
        let t = String::from_utf8_lossy(&got).into_owned();
        if n == 0 && !t.contains("text/event-stream") {
            return None;
        }
        if let Some(d) = t.split_once("data: ").and_then(|d| d.1.split_once("\n\n")).map(|d| d.0.to_string()) {
            break d;
        }
        if n == 0 || got.len() > 60_000 {
            break String::new();
        }
    };
    let app = serde_json::from_str::<Value>(&data).ok().and_then(|v| v["app"].as_str().map(String::from));
    Some(match app.as_deref() {
        Some("모듈") => "시세 모듈",
        Some("감지기" | "에이레네") => "감지기",
        Some("네비") => "모험냥이 네비",
        _ => "다른 네비",
    }.into())
}

/// 함께 켜진 스캐너 exe 와 다른 네비를 3초마다 본다.
/// 다른 네비는 문이 열려 있는지만 두드려 본다: 붙어 있으면 지도를 보는 것으로 알고 더 자주 읽어서 게임이 무거워진다. 이름은 처음 한 번만 묻는다
fn watch(ctl: Arc<Ctl>, hub: Arc<link::Hub>, mine: Option<u16>) {
    let mut names: HashMap<u16, Option<String>> = HashMap::new();
    loop {
        let exe = unsafe { FindWindowW(w!("MohumScanMain"), None) }.is_ok();
        if ctl.exe.swap(exe, Ordering::SeqCst) != exe {
            log(if exe { "[스캐너] 모험냥이 스캐너 exe 가 켜져 있어 쉰다" } else { "[스캐너] exe 가 꺼져서 다시 읽는다" });
            ctl.tell(&hub);
        }
        let exe = unsafe { FindWindowW(w!("MohumQuestMain"), None) }.is_ok();
        if ctl.quest_exe.swap(exe, Ordering::SeqCst) != exe {
            log(if exe { "[퀘스트] 퀘스트 스캐너 exe 가 켜져 있어 쉰다" } else { "[퀘스트] exe 가 꺼져서 다시 읽는다" });
        }
        for p in (nav::NAV_PORT..nav::NAV_PORT + 4).filter(|p| Some(*p) != mine) {
            if dial(p).is_none() {
                names.remove(&p);
            } else {
                names.entry(p).or_insert_with(|| nav_name(p));
            }
        }
        let now = names.values().flatten().next().cloned();
        let mut g = ctl.other.lock().unwrap();
        if *g != now {
            log(&match &now {
                Some(n) => format!("[네비] {n} 이 배 위치를 읽고 있어 쉰다"),
                None => "[네비] 다른 네비가 꺼져서 직접 읽는다".into(),
            });
            *g = now;
        }
        drop(g);
        std::thread::sleep(Duration::from_secs(3));
    }
}

/// 패널에 보일 지금 상태. 바뀌었을 때만, 1초에 4번까지
fn report(ctl: Arc<Ctl>, book: Arc<book::Book>, hub: Arc<link::Hub>, ships: Arc<nav::NavHub>, linked: bool) {
    let (mut last, mut shown) = (Value::Null, Value::Null);
    loop {
        ctl.tell(&hub); // 웹에서 끈 것도 바로 끊는다
        let ship = ships.ship().map(|s| json!({ "x": s["x"], "y": s["y"], "hd": s["hd"].as_f64().or(s["bw"].as_f64()).map(|d| d.round()) }));
        let v = json!({ "kind": "state", "scan": hub.panel(), "exe": ctl.exe.load(Ordering::SeqCst), "other": *ctl.other.lock().unwrap(), "ship": ship, "linked": linked, "quest": quest::state(), "questExe": ctl.quest_exe.load(Ordering::SeqCst) });
        if v != last {
            emit(v.clone());
            last = v;
        }
        let d = book.step(&hub);
        if d != shown {
            emit(d.clone());
            shown = d;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// 기본 브라우저로 모험웹을 연다. 이 프로그램이 직접 켜면 Navigator 를 끌 때 브라우저까지 함께 꺼지므로 탐색기에 맡긴다.
/// 탐색기는 ? 와 = 가 든 주소를 받으면 폴더 창을 연다. 그래서 인터넷 바로가기 파일을 만들어 그것을 열게 한다
fn open_site(port: Option<u16>, on: bool) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut l = LAST.lock().unwrap();
    if l.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
        return;
    }
    *l = Some(Instant::now());
    let url = port.filter(|_| on).map_or(SITE.to_string(), |p| format!("{SITE}?scan={p}"));
    let dir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let f = beside("mohum.url");
    let r = std::fs::write(&f, format!("[InternetShortcut]\r\nURL={url}\r\n")).and_then(|_| std::process::Command::new(format!(r"{dir}\explorer.exe")).arg(&f).spawn());
    log(&format!("[모험웹] 열기 {}", if r.is_ok() { "됨" } else { "실패" }));
}

/// 게임 화면 안내 창들: 만든 스레드에서 메시지를 돌린다
fn windows_thread() {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        hud::create();
        guide::create();
        quest::panel::create();
        let _ = tx.send(());
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    });
    let _ = rx.recv();
}

fn main() {
    capture::set_dpi_aware();
    std::panic::set_hook(Box::new(|i| log(&format!("[오류] 모듈이 멈춤 · {i}"))));
    capture::set_log(log);
    let mut lines = std::io::stdin().lock().lines().map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(&l).ok());
    let Some(hello) = lines.next() else { return };
    if hello["t"] != "hello" {
        std::process::exit(2);
    }
    log(&format!("[켜짐] 모듈 {VERSION} · Navigator {}", hello["navigatorVersion"].as_str().unwrap_or("?")));

    let ctl = Arc::new(Ctl::default());
    let sid = format!("{:x}", SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis()));
    let book = Arc::new(book::Book::open(beside("mohum-book.json")));
    let hub = {
        let (c, b) = (ctl.clone(), book.clone());
        // 모험웹의 「스캐너 끄기」: 패널의 스캐너 스위치를 끈 것과 같다
        Arc::new(link::Hub::new(sid, move || {
            c.scan.store(false, Ordering::SeqCst);
            emit(json!({ "kind": "scan-off" }));
        }).for_module(move |v| b.sync(&v)))
    };
    ctl.set(&hello["input"], &hub);
    windows_thread();
    let port = link::start(hub.clone());
    let ships = Arc::new(nav::NavHub::default());
    ships.set_app("모험냥이", VERSION);
    let nav_port = nav::start_server(ships.clone());
    log(&format!("[연결] 스캐너 자리 {port:?} · 네비 자리 {nav_port:?}"));
    send(&json!({ "t": "ready" }));
    {
        let (c, h) = (ctl.clone(), hub.clone());
        std::thread::spawn(move || watch(c, h, nav_port));
        let (c, b, h, s) = (ctl.clone(), book.clone(), hub.clone(), ships.clone());
        std::thread::spawn(move || report(c, b, h, s, port.is_some() && nav_port.is_some()));
        let (c, h) = (ctl.clone(), hub.clone());
        std::thread::spawn(move || scan::scan(h, move || c.scan_wins()));
        let (c, s) = (ctl.clone(), ships.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3)); // 퀘스트 스캐너 exe 가 있는지 먼저 본다
            quest::run(s, move || c.quest_wins())
        });
        let c = ctl.clone();
        std::thread::spawn(move || quest::sender(move || c.quest_on()));
        let c = ctl.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2)); // 다른 네비가 있는지 먼저 본다
            navread::Reader::new(ships, Default::default(), move || c.nav_wins()).run()
        });
    }
    for l in lines {
        match l["t"].as_str() {
            Some("target") => *ctl.wins.lock().unwrap() = windows_of(&l),
            Some("message") => match l["data"]["kind"].as_str() {
                Some("set") => {
                    ctl.set(&l["data"], &hub);
                }
                Some("pick") => book.pick(&hub, &l["data"]),
                Some("open") => open_site(port, ctl.all.load(Ordering::SeqCst)),
                Some("rescan") => {
                    log("[재스캔] 월드 아틀라스를 처음부터 읽는다");
                    hub.rescan();
                }
                _ => {}
            },
            Some("stop") => break,
            _ => {}
        }
    }
    book.step(&hub);
    book.save();
    log("[꺼짐]");
    std::process::exit(0);
}

#[cfg(test)]
mod module_tests {
    use super::*;

    #[test]
    fn game_windows_from_target_line() {
        let l = json!({"t":"target","hud":{"hwnd":"0x2040A"},"survey":null,"clients":[{"hwnd":"0x10","minimized":false},{"hwnd":"0xFF","minimized":true},{"hwnd":"0x2040A","minimized":false}]});
        assert_eq!(windows_of(&l), [0x10, 0x2040A]);
        assert_eq!(windows_of(&json!({"hud":{"hwnd":"0x2040A"},"survey":{"hwnd":"0x2040A"}})), [0x2040A]);
        assert!(windows_of(&json!({"hud":null,"survey":null})).is_empty());
    }

    /// 늘 켜져 있는 모듈은 읽을 때만 캐릭터를 묻고, 패널에는 정할 때까지 남는다
    #[test]
    fn asks_only_while_reading() {
        let h = link::Hub::new("t".into(), || {}).for_module(|_| ());
        h.status("look", false);
        assert!(!h.unset(1) && h.panel()["ask"] == false);
        h.status("cats", false);
        assert!(h.unset(1));
        h.status("back", false);
        assert!(!h.unset(1) && h.panel()["ask"] == true);
    }

    fn book(n: &str, new: bool) -> book::Book {
        let f = std::env::temp_dir().join(format!("mohum-book-{n}-{}.json", std::process::id()));
        if new {
            let _ = std::fs::remove_file(&f);
        }
        book::Book::open(f)
    }

    /// 고르기 전에 읽은 것도 고른 캐릭터로 가고, 껐다 켜도 웹에 줄 것이 남고, 웹이 저장하면 비운다
    #[test]
    fn keeps_until_web_saves() {
        let (b, h) = (book("keep", true), link::Hub::new("t".into(), || {}).for_module(|_| ()));
        assert!(b.step(&h)["need"] == true && b.step(&h)["ask"] == false);
        h.status("read", true);
        h.add(1, 5);
        assert!(h.unset(1));
        let p = b.step(&h);
        assert!(p["ask"] == true && p["w"] == 1 && p["left"] == 0);
        b.pick(&h, &json!({ "w": 1, "i": 1, "to": [2], "n": " 새이름 " }));
        h.add(1, 8);
        h.atlas(1, 0, ".2".into());
        let p = b.step(&h);
        assert!(p["need"] == false && !h.unset(1) && p["names"][1] == "새이름" && p["dex"] == json!({ "v": "021", "a": ".2" }) && p["left"] == 5, "{p}");
        b.save();
        let (b, h) = (book("keep", false), link::Hub::new("u".into(), || {}).for_module(|_| ()));
        let p = b.step(&h);
        assert!(p["need"] == true && p["i"] == 1 && p["to"] == json!([2]) && p["left"] == 5 && p["met"] == false, "{p}");
        let r = h.reg();
        assert!(r["now"].is_null() && r["c"] == json!({ "1": { "v": "021", "a": ".2", "n": "새이름" }, "2": { "v": "021", "a": "" } }), "{r}");
        // 예전 번호로 온 것이면 남기고, 지금 번호면 비운다
        let c = json!([{ "n": "하나", "v": "", "a": "" }, { "n": "옛이름", "v": "1", "a": "00" }, { "n": "셋", "v": "", "a": "" }]);
        b.sync(&json!({ "seq": "1", "lk": [], "c": c }));
        let p = b.step(&h);
        assert!(p["left"] == 5 && p["names"][1] == "새이름" && p["names"][0] == "하나" && p["dex"] == json!({ "v": "121", "a": "02" }), "{p}");
        let c = json!([{ "n": "하나", "v": "", "a": "" }, { "n": "새이름", "v": "121", "a": "02" }, { "n": "셋", "v": "021", "a": "" }]);
        b.sync(&json!({ "seq": h.reg()["seq"], "lk": [false, true, true], "c": c }));
        let p = b.step(&h);
        assert!(p["left"] == 0 && p["names"][1] == "새이름" && p["lk"][1] == true && h.reg()["c"] == json!({}), "{p}");
        b.save();
        assert!(book("keep", false).step(&h)["met"] == true);
    }

    /// 다른 캐릭터로 바꾸면 그 뒤에 읽은 것만 새 캐릭터로. 두 번째 게임 창은 따로 묻는다
    #[test]
    fn each_window_its_own() {
        let (b, h) = (book("win", true), link::Hub::new("t".into(), || {}).for_module(|_| ()));
        b.pick(&h, &json!({ "w": 0, "i": 0 }));
        h.status("read", true);
        h.add(1, 5);
        assert!(b.step(&h)["w"] == 1);
        b.pick(&h, &json!({ "w": 1, "i": 3 }));
        assert!(h.count(1) == 0 && h.add(1, 5));
        assert!(b.step(&h)["dex"]["v"] == "02");
        h.add(1, 6);
        assert!(b.step(&h)["dex"]["v"] == "06" && h.reg()["c"]["0"]["v"] == "02");
        assert!(h.unset(2));
        h.add(2, 7);
        let p = b.step(&h);
        assert!(p["multi"] == true && p["w"] == 2, "{p}");
        b.pick(&h, &json!({ "w": 2, "i": 1 }));
        assert!(b.step(&h)["dex"]["v"] == "08" && h.reg()["now"]["i"] == 1);
    }

    #[test]
    fn switches() {
        let (c, h) = (Ctl::default(), link::Hub::new("t".into(), || {}));
        *c.wins.lock().unwrap() = vec![1];
        c.set(&json!({}), &h);
        assert!(c.scan_wins() == [1] && c.nav_wins() == [1] && c.quest_wins() == [1]);
        c.set(&json!({"questOff": true}), &h);
        assert!(c.quest_wins().is_empty() && !c.quest_on());
        c.set(&json!({"questHudOff": true, "questSendOff": true}), &h);
        assert!(c.quest_wins() == [1]);
        c.quest_exe.store(true, Ordering::SeqCst);
        assert!(c.quest_wins().is_empty());
        c.quest_exe.store(false, Ordering::SeqCst);
        c.set(&json!({"scanOff": true}), &h);
        assert!(c.scan_wins().is_empty() && c.nav_wins() == [1]);
        *c.other.lock().unwrap() = Some("시세 모듈".into());
        assert!(c.nav_wins().is_empty());
        *c.other.lock().unwrap() = None;
        c.set(&json!({"off": true}), &h);
        assert!(c.quest_wins().is_empty() && c.scan_wins().is_empty() && c.nav_wins().is_empty());
    }

    #[test]
    fn same_version_as_manifest() {
        let m: Value = serde_json::from_str(include_str!("../module/manifest.json")).unwrap();
        assert_eq!(m["version"], VERSION);
    }
}
