//! 퀘스트 스캐너 (mohum-quest 의 읽기를 그대로). 목적지별 알선으로 뽑은 퀘스트를 모으고, 켜 두면 모험웹 서버로 저절로 보낸다.
//! 보내는 것은 목적지·의뢰소·퀘스트 이름·본 횟수뿐이다. 바다에서는 퀘스트를 받을 수 없으므로 쉰다 (2026-12-28 사용자)
#![allow(dead_code)] // 퀘스트 스캐너 exe 만 쓰는 것이 있다
#[path = "../../mohum-quest/src/book.rs"]
pub mod book;
#[path = "../../mohum-quest/src/head.rs"]
mod head;
#[path = "../../mohum-quest/src/map.rs"]
mod map;
#[path = "../../mohum-quest/src/net.rs"]
pub mod net;
#[path = "../../mohum-quest/src/panel.rs"]
pub mod panel;
#[path = "../../mohum-quest/src/read.rs"]
mod read;
#[path = "../../mohum-quest/src/scan.rs"]
mod scan;
#[path = "../../mohum-quest/src/track.rs"]
mod track;

use crate::nav::NavHub;
use crate::{beside, grab, helm, log};
use capture::Hwnd;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::SystemInformation::GetLocalTime;

/// 늘 켜져 있으므로 확인 창도 퀘스트 창도 없으면 1초에 네 번만 본다
static SLOW: AtomicBool = AtomicBool::new(true);
static HUD_ON: AtomicBool = AtomicBool::new(true);
static SEND_ON: AtomicBool = AtomicBool::new(false);
/// 모은 퀘스트 수
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// 보내지 않은 기록이 있을 수 있다. 지난번에 못 보낸 것도 보내도록 처음에는 켜 둔다
static DIRTY: AtomicBool = AtomicBool::new(true);
static SEA: AtomicBool = AtomicBool::new(false);
static SENT: Mutex<String> = Mutex::new(String::new());

/// 새로 적은 뒤 이만큼 모았다가 보낸다. 못 보냈으면 더 쉬었다가
const SEND_EVERY: Duration = Duration::from_secs(60);
const SEND_AGAIN: Duration = Duration::from_secs(600);
/// 바다에 있는지 다시 볼 때까지. 바다에서는 이 확인만 한다 (2026-12-28 사용자: 1초에 한 번)
const SEA_EVERY: Duration = Duration::from_secs(1);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn now() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// 기록이 한 줄 늘었다
fn refresh() {
    DIRTY.store(true, Ordering::SeqCst);
}

pub fn set(hud: bool, send: bool) {
    SEND_ON.store(send, Ordering::SeqCst);
    if HUD_ON.swap(hud, Ordering::SeqCst) && !hud {
        panel::set(None);
    }
}

/// 패널에 보일 것
pub fn state() -> Value {
    json!({ "n": COUNT.load(Ordering::SeqCst), "sea": SEA.load(Ordering::SeqCst), "sent": *SENT.lock().unwrap() })
}

/// 바다에 있나: 이 모듈의 네비가 읽고 있으면 그것으로, 아니면 화면 맨 왼쪽 위 작은 칸에 배의 키가 있는지로 안다.
/// 측량을 쓰지 않아도 되고, 육지에서는 그 자리에 지명이 나온다.
/// 다른 네비에는 묻지 않는다. 붙으면 그쪽이 더 자주 읽어 게임이 무거워진다
struct Sea {
    ships: Arc<NavHub>,
    gr: grab::Grab,
    last: Option<(Hwnd, Instant, bool)>,
}

impl Sea {
    fn at(&mut self, h: Hwnd) -> bool {
        let v = self.ships.at_sea(h) || self.seen(h);
        SEA.store(v, Ordering::SeqCst);
        v
    }

    fn seen(&mut self, h: Hwnd) -> bool {
        if let Some((_, _, v)) = self.last.filter(|l| l.0 == h && l.1.elapsed() < SEA_EVERY) {
            return v;
        }
        let v = self.gr.client(h, Some((0, 0, helm::SIZE, helm::SIZE))).is_some_and(|g| helm::seen(&g));
        self.last = Some((h, Instant::now(), v));
        v
    }
}

/// 읽기. find 가 빈 목록이면 쉰다
pub fn run(ships: Arc<NavHub>, find: impl Fn() -> Vec<Hwnd>) {
    let book = book::Book::open(beside(""));
    COUNT.store(book.quests(), Ordering::SeqCst);
    // 이름 그림을 만드는 데 몇 초 걸린다. 게임을 켤 때까지 미룬다
    while find().is_empty() {
        std::thread::sleep(Duration::from_secs(1));
    }
    let mut w = scan::Watch::new(read::Reader::new(), book);
    w.info = true;
    log(&format!("[퀘스트] 켜짐 · 퀘스트 {} · 기록 {}줄", w.rd.quests.len(), w.book.lines.len()));
    let mut sea = Sea { ships, gr: grab::Grab::new(), last: None };
    scan::run(w, find, move |h| sea.at(h));
}

/// 「목적지별 퀘스트 스캔 내역 서버로 자동전송」
pub fn sender(on: impl Fn() -> bool) {
    let mut wait: Option<(Instant, Duration)> = None;
    loop {
        std::thread::sleep(Duration::from_secs(5));
        if !on() || !SEND_ON.load(Ordering::SeqCst) || wait.is_some_and(|w| w.0.elapsed() < w.1) || !DIRTY.swap(false, Ordering::SeqCst) {
            continue;
        }
        let r = net::put(&book::Book::open(beside("")).lines);
        let (say, next) = match r {
            Ok(0) => continue,
            Ok(n) => (format!("{} 퀘스트 {n}개를 보냈어요", &now()[11..16]), SEND_EVERY),
            Err(_) => {
                DIRTY.store(true, Ordering::SeqCst);
                ("보내지 못했어요. 10분 뒤에 다시 보내요".into(), SEND_AGAIN)
            }
        };
        *SENT.lock().unwrap() = say;
        wait = Some((Instant::now(), next));
    }
}
