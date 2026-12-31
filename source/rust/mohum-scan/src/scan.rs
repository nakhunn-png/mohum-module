//! 게임 화면 받기와 글자 읽기. 스캐너 exe 와 Navigator 모듈(mohum-mod)이 함께 쓴다
use crate::link::Hub;
use crate::read::{self, Banner, Pick, ROW_H, Reader, Row, find_row};
use crate::{VERSION, atlas, beside, cats, grab, guide, hud, log};
use capture::Hwnd;
use recog::Rgb;
use recog::cv::Mask;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 1초에 볼 화면 수 (2026-12-23 사용자)
const FPS: f64 = 120.0;

/// 찾아 둔 목록 창: 고른 줄이 움직이는 칸만 복사하려고 자리를 기억한다
struct Spot {
    h: Hwnd,
    size: (i64, i64),
    /// 복사할 칸 (게임 화면 안쪽 좌표)
    part: (i64, i64, i64, i64),
    /// 그 안에서 고른 줄의 왼쪽 끝·오른쪽 끝과, 아무 줄의 위
    x: (i64, i64),
    y: i64,
    /// 제목 가운데 높이와, 고른 줄이 보일 때 떠 둔 제목 글자
    cy: Option<i64>,
    bar: Option<Mask>,
    lost: Option<Instant>,
    key: Vec<u8>,
}

impl Spot {
    /// title = 제목 가운데 높이. 알면 목록 창만, 모르면 위아래로 9줄씩 넉넉히
    fn new(h: Hwnd, size: (i64, i64), r: Row, title: Option<i64>) -> Self {
        let (y0, y1) = title.map_or((r.y - 270, r.y + 260), |c| (c - 14, c + 256));
        let part = ((r.x0 - 6).max(0), y0.max(0), (r.x0 + 676).min(size.0), y1.min(size.1));
        Spot { h, size, part, x: (r.x0 - part.0, r.x1 - part.0), y: r.y - part.1, cy: title.map(|c| c - part.1), bar: None, lost: None, key: vec![] }
    }

    /// 목록 창은 늘 게임 화면 가운데에 뜬다: 크기만 알면 자리를 미리 안다 (1600×900, 1680×1050 캡처에서 같음)
    fn guess(h: Hwnd, size: (i64, i64)) -> Self {
        let r = Row { x0: size.0 / 2 - 339, x1: size.0 / 2 - 339 + 277, y: size.1 / 2 - 135 };
        Self::new(h, size, r, Some(r.y + 9 - 61))
    }

    /// 복사한 칸에서 고른 줄: 줄 자리(20px 간격)만 본다
    fn row(&self, g: &Rgb) -> Option<Row> {
        let mut y = self.y.rem_euclid(ROW_H);
        while y + ROW_H <= g.h as i64 {
            let r = find_row(&g.crop(self.x.0 - 2, y, self.x.1 + 3, y + ROW_H));
            if let Some(r) = r.filter(|r| r.y == 0) {
                return Some(Row { x0: self.x.0 - 2 + r.x0, x1: self.x.0 - 2 + r.x1, y });
            }
            y += ROW_H;
        }
        None
    }

    /// 마우스 휠로 내려서 고른 줄이 안 보여도, 목록 제목이 그대로면 아직 열려 있는 것이다 (2026-12-24 사용자)
    fn sheet(&self, g: &Rgb) -> Option<Row> {
        let (cy, bar) = (self.cy?, self.bar.as_ref()?);
        read::same_bar(bar, &read::bar(g, self.x.0, cy)).then_some(self.gone())
    }

    fn gone(&self) -> Row {
        Row { x0: self.x.0, x1: self.x.1, y: read::GONE }
    }

    /// 고른 줄 없이 목록 찾기: 제목을 알아보고 이름도 한 줄은 읽혀야 한다
    fn open(&mut self, g: &Rgb, rd: &mut Reader) -> bool {
        let Some(cy) = self.cy else { return false };
        let r = self.gone();
        let hit = rd.title_at(g, r, cy).is_some_and(|t| rd.others(g, r, t).iter().any(|p| !matches!(p.0, Pick::Unknown(..))));
        if hit {
            self.bar = Some(read::bar(g, self.x.0, cy));
        }
        hit
    }

    /// 처음 찾은 목록에서 제목이 정말 어디 있는지 보고 자리를 맞춘다. r = 고른 줄, g = off 부터 떠 온 그림 (r·off 는 게임 화면 안쪽 좌표). 제목을 못 알아보면 false
    fn fit(&mut self, r: Row, g: &Rgb, off: (i64, i64), rd: &mut Reader) -> bool {
        let q = Row { x0: r.x0 - off.0, x1: r.x1 - off.0, y: r.y - off.1 };
        let Some((_, Some((_, cy)))) = rd.read(g, q) else { return false };
        if self.cy != Some(cy + off.1 - self.part.1) {
            *self = Spot::new(self.h, self.size, r, Some(cy + off.1));
        }
        true
    }

    /// 제목을 못 알아봐도 발견물 이름이 두 줄 넘게 읽히면 목록이 열려 있는 것이다
    /// (2026-12-25 커뮤니티 제보: ↓ 키는 되는데 휠로 내리면 못 읽는 PC)
    fn names(&self, g: &Rgb, rd: &mut Reader) -> Option<Row> {
        let r = self.gone();
        (rd.others(g, r, ("", self.cy?)).iter().filter(|p| !matches!(p.0, Pick::Unknown(..))).count() > 1).then_some(r)
    }

    /// 우리가 두른 빨간 네모를 지운 그림
    fn clean(&self, mut g: Rgb) -> Rgb {
        if let Some(cy) = self.cy {
            read::unframe(&mut g, self.x, cy);
        }
        g
    }

    /// 고른 줄 옆에 띄울 HUD 자리 (화면 좌표)
    fn hud(&self, r: Row, s: f64) -> hud::Show {
        let c = capture::client_rect_screen(self.h);
        let at = |v: i64| (v as f64 * s).round() as i32;
        let x = self.part.0 + self.x.0;
        hud::Show { right: c.0 + at(x + 698), left: c.0 + at(x - 26), cy: c.1 + at(self.part.1 + r.y + ROW_H / 2), scale: s, ..Default::default() }
    }
}

/// 화면이 바뀐 때마다 읽는 쪽으로 보내는 그림
struct Shot {
    g: Rgb,
    r: Row,
    /// 고른 줄이 없을 때(r.y = GONE): 제목 가운데 높이. hud 는 맨 위(y 0)에서 잰 자리
    cy: i64,
    w: u32,
    hud: hud::Show,
    /// 분류 안내를 띄울 자리 (목록 창 왼쪽 위, 화면 좌표)
    side: Option<(i32, i32)>,
    /// 그림 g 의 왼쪽 위 (화면 좌표)
    at: (i32, i32),
}

pub fn save_miss(n: usize, g: &Rgb) {
    let d = beside("못 읽은 이름");
    let _ = std::fs::create_dir_all(&d);
    let _ = recog::pngio::save_rgb(&d.join(format!("{n}.png")), g);
}

/// 이름이 같은 발견물 가운데 아직 어느 것인지 못 읽어 클릭해야 하는 줄.
/// 그 이름을 모두 읽었거나, 이 분류를 게임에 적힌 수만큼 다 읽었으면 없다 (2026-12-24 사용자)
fn twins(hub: &Hub, rd: &Reader, w: u32, cat: &str, l: &[(Pick, Row)], pick: Option<(&Pick, Row)>) -> Vec<(String, Row)> {
    let all: Vec<(&Pick, Row)> = l.iter().map(|(p, r)| (p, *r)).chain(pick).collect();
    // 위아래로 가장 가까운, 이름만으로 아는 발견물과 몇 줄 떨어졌는지
    let near = |y: i64| -> Vec<(u32, i64)> {
        let ids = || all.iter().filter_map(|(p, r)| if let Pick::Id(i) = p { Some((*i, (y - r.y) / ROW_H)) } else { None }).filter(|i| rd.twin(i.0).is_none());
        ids().filter(|i| i.1 > 0).min_by_key(|i| i.1).into_iter().chain(ids().filter(|i| i.1 < 0).max_by_key(|i| i.1)).collect()
    };
    let mut out = vec![];
    for (p, r) in &all {
        match p {
            Pick::Id(i) => {
                if let Some(n) = rd.twin(*i) {
                    hub.add(w, *i);
                    hub.put(w, cat, *i);
                    hub.twin(w, cat, n, &near(r.y), true);
                }
            }
            Pick::Same(n) => {
                if !hub.twin(w, cat, n, &near(r.y), false) {
                    out.push((n.clone(), *r));
                }
            }
            _ => {}
        }
    }
    let (got, need, _) = hub.cat(w, cat);
    if need.is_some_and(|n| got >= n as usize) {
        return vec![];
    }
    out.retain(|(n, _)| { let ids = rd.same(n, cat); ids.is_empty() || !hub.has(w, &ids) });
    out
}

/// 글자는 있는데 어느 발견물인지 못 읽은 줄 (2026-12-26 사용자: 여기에도 빨간 네모)
fn unread(g: &Rgb, l: &[(Pick, Row)], pick: Option<(&Pick, Row)>) -> Vec<Row> {
    l.iter().map(|(p, r)| (p, *r)).chain(pick).filter(|(p, _)| matches!(p, Pick::Unknown(..))).map(|x| x.1).filter(|r| read::texty(g, *r)).collect()
}

/// 목록·세계지도 말고 더 읽을 창 (스캐너의 메모리얼 앨범, memo.rs). 모듈은 쓰지 않는다
#[allow(unused_variables)]
pub trait Extra {
    /// 창이 떠 있어 따라가는 중인가
    fn on(&self) -> bool {
        false
    }
    fn close(&mut self) {}
    /// 창이 뜰 자리만 잠깐 본다
    fn guess(&mut self, gr: &mut grab::Grab, h: Hwnd, size: (i64, i64)) -> bool {
        false
    }
    /// 화면 전체에서 찾는다
    fn search(&mut self, g: &Rgb) -> bool {
        false
    }
    /// 창이 떠 있는 동안 한 장씩
    fn step(&mut self, gr: &mut grab::Grab, h: Hwnd, s: f64, size: (i64, i64), w: u32, hub: &Hub) {}
}

impl Extra for () {}

/// 웹에서 등록할 캐릭터를 정하지 않았을 때 게임 화면에 크게 띄우는 말 (2026-12-26 사용자)
const ASK: &str = "먼저 몇 번 캐릭터에 등록하는지 웹에서 설정해주세요";
// 「등록하기」를 눌러야 한다는 것을 게임 화면에서도 알린다 (2026-12-31 사용자)
const ASK_MODULE: &str = "먼저 몇 번 캐릭터에 등록하는지 모험냥이 모듈에서 설정해주세요\n「등록하기」를 눌러야 발견물이 스캔돼요";
const ASK_WINDOW: &str = "먼저 몇 번 캐릭터에 등록하는지 모험냥이 스캐너 창에서 설정해주세요\n「등록하기」를 눌러야 발견물이 스캔돼요";

fn ask_text(hub: &Hub) -> &'static str {
    match (hub.is_module(), hub.prog()) {
        (false, _) => ASK,
        (true, "모듈") => ASK_MODULE,
        _ => ASK_WINDOW,
    }
}

/// c = 게임 화면 (화면 좌표). 목록을 읽는 칸을 피해 위쪽 가운데에
pub fn ask_panel(c: (i32, i32, i32, i32), s: f64, say: &str) -> guide::Panel {
    let mut p = guide::Panel { side: guide::Side::Center, x: (c.0 + c.2) / 2, y: c.1 + ((c.3 - c.1) as f64 * 0.06).round() as i32, scale: s, ..Default::default() };
    say.lines().for_each(|l| p.text(guide::Mark::Warn, l));
    p
}

/// 글자 읽기. 화면 받기와 따로 돌아서, 읽는 동안에도 화면을 놓치지 않는다
fn reader(hub: Arc<Hub>, rd: Arc<Mutex<Reader>>, rx: Receiver<Shot>) {
    let mut told: HashSet<String> = HashSet::new();
    let mut seen: HashMap<Vec<u8>, u32> = HashMap::new();
    let mut next: Option<Shot> = None;
    loop {
        let Some(s) = next.take().or_else(|| rx.recv().ok()) else { return };
        let wheel = s.r.y == read::GONE;
        let (pick, cat) = if wheel {
            (None, rd.lock().unwrap().title_at(&s.g, s.r, s.cy))
        } else {
            let Some((p, t)) = rd.lock().unwrap().read(&s.g, s.r) else { continue };
            (Some(p), t)
        };
        // 제목을 못 알아봐도 줄 자리는 안다: 분류를 모르는 채로("") 이름만 읽는다
        let cat = cat.or((s.cy > 0).then_some(("", s.cy)));
        let known = cat.is_some_and(|t| !t.0.is_empty());
        let mut tag: Option<(String, &str, i64)> = None; // 휠로 내릴 때 띄울 알림 (이름, 말, 줄 높이)
        let mut boxes = vec![]; // 클릭해야 하는 줄
        let mut miss = vec![]; // 못 읽은 줄
        // 보이는 나머지 줄도 읽는다: 빨리 내리거나 목록을 늦게 찾아도 빠지지 않게
        if let Some(t) = cat {
            let l = rd.lock().unwrap().others(&s.g, s.r, t);
            if known {
                boxes = twins(&hub, &rd.lock().unwrap(), s.w, t.0, &l, pick.as_ref().map(|p| (p, s.r)));
            }
            miss = unread(&s.g, &l, pick.as_ref().map(|p| (p, s.r)));
            for (p, q) in l {
                match p {
                    Pick::Id(id) => {
                        hub.add(s.w, id);
                        if known {
                            hub.put(s.w, t.0, id);
                        }
                        tag = Some((rd.lock().unwrap().name_of(id).into(), "발견", q.y));
                    }
                    // 배경이 비친 것일 수 있어, 자리를 옮겨서도 똑같이 못 읽을 때만 남긴다
                    Pick::Unknown(n, sc) if sc > 0.6 => {
                        let c = seen.entry(read::shape(&s.g, q)).or_default();
                        *c += 1;
                        if *c == 3 && told.len() < 300 && told.insert(format!("{n}{sc:.2}")) {
                            log(&format!("[못 읽음] 분류 {} · 비슷한 이름 {n} ({sc:.2})", t.0));
                            save_miss(told.len(), &s.g.crop(q.x0, q.y, q.x1, q.y + ROW_H));
                        }
                    }
                    _ => {}
                }
            }
            // 이름이 같은 발견물은 골라서 설명문이 보여야 가린다: 휠로는 등록이 안 되니 알려 준다
            for (n, q) in boxes.iter().filter(|_| wheel) {
                hub.same(s.w, t.0, n, true);
                tag = Some((cats::click(n), "", q.y));
            }
        }
        if let (Some(Pick::Id(id)), Some(t)) = (&pick, cat.filter(|_| known)) {
            hub.put(s.w, t.0, *id);
            hub.add(s.w, *id);
            cats::clear(&hub, &rd.lock().unwrap(), s.w, t.0);
        }
        // 이 분류에서 몇 개를 읽었는지 목록 창 왼쪽에 (2026-12-24 사용자)
        if let (Some(t), Some((x, y))) = (cat, s.side.filter(|_| hub.is_open())) {
            let p = cats::beside_list(&hub, s.w, t.0).map(|p| guide::Panel { x, y, scale: s.hud.scale, ..p });
            // 게임에 적힌 수만큼 다 읽었으면 못 읽은 줄도 알리지 않는다
            let (got, need, _) = hub.cat(s.w, t.0);
            if need.is_some_and(|n| got >= n as usize) {
                miss.clear();
            }
            let rows: Vec<_> = boxes.iter().map(|(_, q)| q).chain(&miss).map(|q| (q.x0, q.x1, q.y)).collect();
            guide::set([p, None, cats::red(s.at, s.hud.scale, &rows)]);
        }
        let show = |name: &str, tail: &str| {
            if hub.is_open() {
                hud::set(Some(hud::Show { name: name.into(), tail: tail.into(), ..s.hud.clone() }));
            }
        };
        let Some(pick) = pick else {
            // 휠: 맨 아래에 읽은 줄 옆에 띄운다
            hud::set(tag.filter(|_| hub.is_open()).map(|(name, tail, y)| {
                let cy = s.hud.cy + (y as f64 * s.hud.scale).round() as i32;
                hud::Show { name, tail: tail.into(), cy, ..s.hud.clone() }
            }));
            continue;
        };
        if let Pick::Id(id) = pick {
            hub.add(s.w, id);
            show(rd.lock().unwrap().name_of(id), "발견");
            continue;
        }
        // 줄이 바뀌는 순간이거나 설명문이 늦게 그려지는 중일 수 있다: 잠깐 사이 화면이 또 바뀌면 그것을 읽는다
        match rx.recv_timeout(Duration::from_millis(60)) {
            Ok(n) => next = Some(n),
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                let cat = cat.map_or("모름", |c| c.0);
                let (name, msg) = match &pick {
                    Pick::Same(n) => (n.as_str(), format!("{n} : 같은 이름이 여럿인데 설명문으로 못 가림 (게임 분류 {cat})")),
                    Pick::Unknown(n, sc) => ("", format!("분류 {cat} · 비슷한 이름 {n} ({sc:.2})")),
                    Pick::Id(_) => continue,
                };
                show(name, "못 읽음");
                if told.len() < 300 && told.insert(msg.clone()) {
                    log(&format!("[못 읽음] {msg}"));
                    save_miss(told.len(), &s.g);
                }
            }
        }
    }
}

/// 화면 받기: 고른 줄이나 설명문이 바뀐 그림만 읽는 쪽으로 보낸다. find = 지금 읽어도 되는 게임 창들
#[allow(dead_code)] // 모듈이 쓴다
pub fn scan(hub: Arc<Hub>, find: impl Fn() -> Vec<Hwnd>) {
    scan_with(hub, find, ())
}

/// scan 과 같고, more 의 창도 함께 읽는다
pub fn scan_with(hub: Arc<Hub>, find: impl Fn() -> Vec<Hwnd>, mut more: impl Extra) {
    let rd = Arc::new(Mutex::new(Reader::new()));
    log(&format!("[켜짐] Ver {VERSION} · 도감 {}", rd.lock().unwrap().len()));
    let (tx, rx) = channel();
    {
        let (hub, rd) = (hub.clone(), rd.clone());
        std::thread::spawn(move || reader(hub, rd, rx));
    }
    let mut gr = grab::Grab::new();
    let mut known: Vec<Hwnd> = vec![]; // 창 번호 = 자리 + 1 (새 창은 뒤에 붙인다)
    let mut wins: Vec<Hwnd> = vec![];
    let mut t_wins: Option<Instant> = None;
    let mut spot: Option<Spot> = None;
    let mut atlas = atlas::Watch::new();
    let mut cats = cats::Watch::default();
    let mut t_full: Option<Instant> = None;
    let mut t_gone: Option<Instant> = None; // 분류 화면이 사라진 때
    let (mut frames, mut t_open) = (0u32, Instant::now());
    let mut titleless = false; // 제목을 못 알아본 것을 기록했나
    let say = |st: &'static str, open: bool| {
        if hub.status(st, open) {
            log(&format!("[상태] {st}"));
        }
        if !open {
            hud::set(None);
            guide::set(Default::default());
        }
    };
    loop {
        let t0 = Instant::now();
        if t_wins.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            wins = find();
            for h in &wins {
                if !known.contains(h) {
                    known.push(*h);
                }
            }
            t_wins = Some(Instant::now());
        }
        let fg = capture::foreground();
        if !wins.contains(&fg) {
            spot = None;
            atlas.close();
            cats.close();
            more.close();
            guide::warn(None);
            say(if wins.is_empty() { "none" } else { "back" }, false);
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        let w = known.iter().position(|h| *h == fg).map_or(1, |i| i as u32 + 1);
        let s = capture::dpi_scale(fg);
        // 등록할 캐릭터를 고르기 전에는 아무것도 읽지 않는다 (2027-01-01 사용자)
        if hub.unset(w) {
            spot = None;
            atlas.close();
            cats.close();
            more.close();
            say("look", false);
            guide::warn(Some(ask_panel(capture::client_rect_screen(fg), s, ask_text(&hub))));
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        guide::warn(None);
        let (cw, ch) = capture::client_size(fg);
        let size = ((cw as f64 / s).round() as i64, (ch as f64 / s).round() as i64);
        if spot.as_ref().is_some_and(|p| p.h != fg || p.size != size) {
            spot = None;
        }
        let Some(p) = &mut spot else {
            // 「입항허가」 창 (월드 아틀라스)
            if atlas.on() {
                atlas.step(&mut gr, fg, s, size, w, &hub);
                std::thread::sleep(Duration::from_secs_f64(1.0 / FPS).saturating_sub(t0.elapsed()));
                continue;
            }
            // 메모리얼 앨범
            if more.on() {
                more.step(&mut gr, fg, s, size, w, &hub);
                std::thread::sleep(Duration::from_millis(16).saturating_sub(t0.elapsed()));
                continue;
            }
            // 발견물 분류 화면
            if cats.on() {
                if !cats.step(&mut gr, fg, s, size, w, &hub, &rd) && !cats.on() {
                    // 분류를 열었다: 잠깐은 목록이 뜰 자리만 자주 본다 (전체 찾기는 느리다)
                    (t_full, t_gone) = (Some(t0), Some(t0));
                }
                std::thread::sleep(Duration::from_millis(16).saturating_sub(t0.elapsed()));
                continue;
            }
            if cats.guess(&mut gr, fg, size, &rd) {
                say("cats", false);
                continue;
            }
            if atlas.guess(&mut gr, fg, size) {
                say("map", false);
                continue;
            }
            if more.guess(&mut gr, fg, size) {
                say("memo", false);
                continue;
            }
            // 목록이 뜰 자리를 1초에 30번 보고, 거기 없으면 전체를 1초에 한 번 찾는다
            let mut p = Spot::guess(fg, size);
            let g = gr.client(fg, Some(p.part));
            let r = g.as_ref().and_then(|g| p.row(g));
            if let (Some(g), Some(r)) = (&g, r) {
                let (off, mut rd) = ((p.part.0, p.part.1), rd.lock().unwrap());
                let r = Row { x0: r.x0 + off.0, x1: r.x1 + off.0, y: r.y + off.1 };
                // 제목이 여기 없으면 다른 높이에 떠 있는 것일 수 있어 화면 전체에서 본다
                let full = if p.fit(r, g, off, &mut rd) { None } else { gr.client(fg, None) };
                if full.is_some_and(|f| !p.fit(r, &f, (0, 0), &mut rd)) && !titleless {
                    titleless = true;
                    log("[제목 못 알아봄] 분류 이름 없이 발견물 이름만으로 읽는다");
                    let _ = std::fs::create_dir_all(beside("못 읽은 이름"));
                    let _ = recog::pngio::save_rgb(&beside("못 읽은 이름").join("제목.png"), g);
                }
            }
            if r.is_some() || g.is_some_and(|g| p.open(&g, &mut rd.lock().unwrap())) {
                log(&format!("[목록 찾음] 화면 {}x{}", size.0, size.1));
                spot = Some(p);
                (frames, t_open) = (0, Instant::now());
                continue;
            }
            if t_full.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
                let nap = if t_gone.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) { 8 } else { 33 };
                std::thread::sleep(Duration::from_millis(nap).saturating_sub(t0.elapsed()));
                continue;
            }
            t_full = Some(Instant::now());
            let Some(g) = gr.client(fg, None).filter(|g| g.data.iter().step_by(997).any(|v| *v > 24)) else {
                say("shot", false);
                continue;
            };
            if atlas.search(&g) {
                say("map", false);
                continue;
            }
            if more.search(&g) {
                say("memo", false);
                continue;
            }
            let mut rd = rd.lock().unwrap();
            let hit = find_row(&g).and_then(|r| match rd.read(&g, r) {
                Some((Pick::Unknown(..), None)) | None => None,
                Some((_, t)) => Some((r, t.map(|t| t.1))),
            });
            match hit {
                Some((r, t)) => {
                    log(&format!("[목록 찾음] {}자리 {},{} · 화면 {}x{}", if t.is_none() { "제목은 못 알아봤지만 고른 줄로 찾음 · " } else { "" }, r.x0, r.y, g.w, g.h));
                    spot = Some(Spot::new(fg, size, r, t));
                    (frames, t_open) = (0, Instant::now());
                }
                None => {
                    let at = rd.unrep(&g);
                    if let Some(at) = at {
                        log(&format!("[분류 화면 찾음] 자리 {},{} · 화면 {}x{}", at.0, at.1, size.0, size.1));
                        cats.found(at, size);
                    }
                    let st = match rd.banner(&g) {
                        _ if at.is_some() => "cats",
                        Some(Banner::Cats) => "cats",
                        Some(Banner::List) => "row",
                        None => "look",
                    };
                    drop(rd);
                    say(st, false);
                }
            }
            continue;
        };
        let g = gr.client(fg, Some(p.part)).map(|g| p.clean(g));
        frames += 1;
        let hit = g.as_ref().and_then(|g| p.row(g).or_else(|| p.sheet(g)));
        // 분류 화면으로 돌아갔으면 기다리지 않고 바로 넘어간다
        let back = hit.is_none() && cats.guess(&mut gr, fg, size, &rd);
        let hit = hit.or_else(|| g.as_ref().filter(|_| !back).and_then(|g| p.names(g, &mut rd.lock().unwrap())));
        match g.and_then(|g| hit.map(|r| (g, r))) {
            Some((g, r)) => {
                p.lost = None;
                say("read", true);
                let (wheel, cy) = (r.y == read::GONE, p.cy.unwrap_or(0));
                let key = if wheel { read::sheet_key(&g, r, cy) } else { read::key(&g, r) };
                if key != p.key {
                    p.key = key;
                    if !wheel && p.cy.is_some() {
                        p.bar = Some(read::bar(&g, p.x.0, cy));
                    }
                    let hud = p.hud(Row { y: if wheel { 0 } else { r.y }, ..r }, s);
                    let top = p.hud(Row { y: 0, ..r }, s);
                    let side = p.cy.map(|c| (top.left, top.cy + ((c - 40) as f64 * s).round() as i32));
                    let o = capture::client_rect_screen(fg);
                    let at = (o.0 + (p.part.0 as f64 * s).round() as i32, o.1 + (p.part.1 as f64 * s).round() as i32);
                    let _ = tx.send(Shot { hud, g, r, cy, w, side, at });
                }
            }
            None => {
                let t = *p.lost.get_or_insert_with(Instant::now);
                // 네모가 분류 화면의 글자를 가리지 않게 바로 지운다. 목록이 다시 보이면 새로 읽어서 띄운다
                guide::unframe();
                p.key.clear();
                if back || t.elapsed() > Duration::from_millis(200) {
                    log(&format!("[목록] {:.0}초 · 화면 {frames}장(1초에 {:.0}장) · 이 창에서 읽은 발견물 {}개", t_open.elapsed().as_secs_f64(), frames as f64 / t_open.elapsed().as_secs_f64(), hub.count(w)));
                    spot = None;
                    t_full = None; // 분류 화면으로 돌아갔을 수 있으니 바로 본다
                    say(if back { "cats" } else { "look" }, false);
                    if back {
                        continue;
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_secs_f64(1.0 / FPS).saturating_sub(t0.elapsed()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 게임 화면(1600×900)에 목록 창을 얹고 고른 줄을 한 줄씩 내리며, 실제와 같은 길(찾기 → 칸만 복사 → 읽기)로 읽는다
    #[test]
    fn follows_the_selected_row() {
        let names = ["로스킬레 대성당", "파간유적", "아부심벨 신전", "노틀담 대성당", "브리하티슈바라 사원", "현공사", "룩소르 카르낙 신전", "주간티아", "악숨 석주군", "양 머리의 스핑크스"];
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/list_b.png");
        let g = recog::pngio::load_rgb(&std::fs::read(p).unwrap()).unwrap();
        let r0 = find_row(&g).unwrap();
        let (mut rd, mut spot, mut slow) = (Reader::new(), None::<Spot>, 0.0f64);
        let (cw, ch, ox, oy) = (1600usize, 900usize, 440usize, 229usize);
        for (k, name) in names.iter().enumerate() {
            let mut c = Rgb::new(cw, ch, vec![30; cw * ch * 3]);
            for y in 0..g.h {
                for x in 0..g.w {
                    let mut q = g.px(x, y);
                    // 첫 줄의 청록을 남색으로, k 번째 줄의 바탕을 청록으로
                    let (yy, xx) = (y as i64 - r0.y, x as i64);
                    if (r0.x0..=r0.x1).contains(&xx) && yy >= 0 && yy < ROW_H * 10 {
                        let ink = q[1] > 200 && q[2] > 200 && q[0] > 90;
                        if yy / ROW_H == k as i64 { if !ink { q = [58, 158, 148] } } else if yy / ROW_H == 0 && !ink { q = [10, 15, 60] }
                    }
                    let i = ((y + oy) * cw + x + ox) * 3;
                    c.data[i..i + 3].copy_from_slice(&q);
                }
            }
            let s = spot.get_or_insert_with(|| Spot::new(1, (cw as i64, ch as i64), find_row(&c).unwrap(), rd.read(&c, find_row(&c).unwrap()).unwrap().1.map(|t| t.1)));
            let part = c.crop(s.part.0, s.part.1, s.part.2, s.part.3);
            let t = Instant::now();
            let row = s.row(&part).unwrap_or_else(|| panic!("{name}: 고른 줄을 못 찾음"));
            let (pick, cat) = rd.read(&part, row).unwrap();
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            slow = slow.max(if k > 0 { ms } else { 0.0 });
            println!("{k} {name} {pick:?} {cat:?} {ms:.1}ms");
            assert!(matches!(pick, Pick::Id(_)) && cat.map(|c| c.0) == Some("종교건축물"), "{name} {pick:?} {cat:?}");
        }
        println!("가장 느린 줄 {slow:.1}ms");
        assert!(slow < 30.0, "너무 느림 {slow:.1}ms");
    }

    /// 목록 자리를 미리 맞히는지 (사용자 캡처의 창 크기와 고른 줄 자리), 그 한 장으로 보이는 열 줄을 다 읽는지
    #[test]
    fn one_shot_reads_all_rows() {
        let load = |f: &str| recog::pngio::load_rgb(&std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(f)).unwrap()).unwrap();
        // 자른 그림의 왼쪽 위가 게임 화면 안쪽에서 어디였는지 (캡처 좌표 - 테두리 2, 제목 줄 39)
        for (f, size, at, n) in [("list_a.png", (1600, 900), (438i64, 229i64), 7), ("list_b.png", (1680, 1050), (478, 303), 10), ("list_d.png", (1680, 1050), (478, 303), 10), ("list_e.png", (1680, 1050), (478, 303), 10)] {
            let g = load(f);
            let p = Spot::guess(1, size);
            let part = g.crop(p.part.0 - at.0, p.part.1 - at.1, p.part.2 - at.0, p.part.3 - at.1);
            let r = p.row(&part).unwrap_or_else(|| panic!("{f} 자리 {:?} 진짜 {:?}", p.part, find_row(&g)));
            let mut rd = Reader::new();
            let (pick, t) = rd.read(&part, r).unwrap();
            let l = rd.others(&part, r, t.expect("제목"));
            let ids: HashSet<u32> = l.iter().chain([&(pick, r)]).filter_map(|x| if let Pick::Id(i) = x.0 { Some(i) } else { None }).collect();
            println!("{f}: {}", ids.iter().map(|i| rd.name_of(*i)).collect::<Vec<_>>().join(" · "));
            assert_eq!(ids.len(), n, "{f} {l:?}");
        }
    }

    /// ↓ 키를 꾹 누른 것처럼 한 분류를 끝까지 내린다. 목록을 8줄 늦게 찾아도, 두 줄씩 건너뛰어도 하나도 빠지지 않아야 한다
    #[test]
    fn holding_down_misses_nothing() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/list_b.png");
        let base = recog::pngio::load_rgb(&std::fs::read(p).unwrap()).unwrap();
        let r0 = find_row(&base).unwrap();
        let names: Vec<&str> = include_str!("disc.tsv").lines().filter_map(|l| l.split_once("\t종교건축물\t").map(|x| x.1)).collect();
        assert_eq!(names.len(), 94);
        let mut f = recog::font::Gulim::che(14).unwrap();
        let glyphs: Vec<_> = names.iter().map(|n| f.render(n, 0, 0).unwrap()).collect();
        for skip in [1usize, 2] {
            let hub = Arc::new(Hub::new("t".into(), || {}));
            let rd = Arc::new(Mutex::new(Reader::new()));
            let (tx, rx) = channel();
            let (h2, r2) = (hub.clone(), rd.clone());
            let j = std::thread::spawn(move || reader(h2, r2, rx));
            let (mut n, t) = (0, Instant::now());
            for sel in (8..94).step_by(skip).chain([93]) {
                let top = (sel as i64 - 9).max(0) as usize; // 맨 아래 줄에 닿으면 목록이 밀린다
                let mut g = base.clone();
                for k in 0..10 {
                    let (y0, on) = (r0.y as usize + k * 20, top + k == sel);
                    for y in y0..(y0 + 20).min(g.h) {
                        for x in r0.x0 as usize..=r0.x1 as usize {
                            let i = (y * g.w + x) * 3;
                            g.data[i..i + 3].copy_from_slice(if on { &[58, 158, 148] } else { &[10, 15, 60] });
                        }
                    }
                    let m = &glyphs[top + k];
                    for y in 0..m.h {
                        for x in 0..m.w {
                            if m.at(x, y) > 100.0 {
                                let i = ((y0 + 3 + y) * g.w + r0.x0 as usize + 22 + x) * 3;
                                g.data[i..i + 3].copy_from_slice(&[255, 255, 255]);
                            }
                        }
                    }
                }
                let r = find_row(&g).unwrap();
                tx.send(Shot { hud: Default::default(), g, r, cy: 0, w: 1, side: None, at: (0, 0) }).unwrap();
                n += 1;
            }
            drop(tx);
            j.join().unwrap();
            let ms = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
            println!("{skip}줄씩: {}개 / 94개 · 한 장 {ms:.1}ms", hub.count(1));
            assert_eq!(hub.count(1), 94);
        }
    }

    /// 마우스 휠로 내리면 고른 줄(첫 줄)이 화면 밖으로 나간다. 세 줄씩 넘겨도 끝까지 다 읽고, 목록이 닫히면 놓아야 한다
    #[test]
    fn wheel_without_selected_row() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/list_b.png");
        let base = recog::pngio::load_rgb(&std::fs::read(p).unwrap()).unwrap();
        let (size, at) = ((1680i64, 1050i64), (478i64, 303i64)); // one_shot_reads_all_rows 와 같은 자리
        let names: Vec<&str> = include_str!("disc.tsv").lines().filter_map(|l| l.split_once("\t종교건축물\t").map(|x| x.1)).collect();
        let mut f = recog::font::Gulim::che(14).unwrap();
        let glyphs: Vec<_> = names.iter().map(|n| f.render(n, 0, 0).unwrap()).collect();
        let r0 = find_row(&base).unwrap();
        // top 번째 이름부터 보이고 첫 이름을 고른 화면에서, 스캐너가 복사하는 칸
        let scene = |spot: &Spot, top: usize| {
            let mut g = base.clone();
            for k in 0..10 {
                let (y0, on) = (r0.y as usize + k * 20, top + k == 0);
                for y in y0..(y0 + 20).min(g.h) {
                    for x in r0.x0 as usize..=r0.x1 as usize {
                        let i = (y * g.w + x) * 3;
                        g.data[i..i + 3].copy_from_slice(if on { &[58, 158, 148] } else { &[10, 15, 60] });
                    }
                }
                let m = &glyphs[top + k];
                for (i, _) in (0..m.w * m.h).map(|i| (i, m.at(i % m.w, i / m.w))).filter(|v| v.1 > 100.0) {
                    let i = ((y0 + 3 + i / m.w) * g.w + r0.x0 as usize + 22 + i % m.w) * 3;
                    g.data[i..i + 3].copy_from_slice(&[255, 255, 255]);
                }
            }
            g.crop(spot.part.0 - at.0, spot.part.1 - at.1, spot.part.2 - at.0, spot.part.3 - at.1)
        };
        for late in [false, true] {
            let hub = Arc::new(Hub::new("t".into(), || {}));
            let rd = Arc::new(Mutex::new(Reader::new()));
            let mut spot = Spot::guess(1, size);
            let (tx, rx) = channel();
            let (h2, r2) = (hub.clone(), rd.clone());
            let j = std::thread::spawn(move || reader(h2, r2, rx));
            let (mut gone, mut n) = (0, 0);
            for top in (0..=84usize).step_by(3) {
                let g = scene(&spot, top);
                if late && top == 0 {
                    continue; // 고른 줄이 이미 안 보일 때 목록을 찾는 경우
                }
                if late && spot.bar.is_none() {
                    assert!(spot.row(&g).is_none() && spot.open(&g, &mut rd.lock().unwrap()), "고른 줄 없이 목록을 못 찾음");
                }
                let r = spot.row(&g).or_else(|| spot.sheet(&g)).unwrap_or_else(|| panic!("{top}줄 내린 화면에서 목록을 놓침"));
                let cy = spot.cy.unwrap();
                if r.y == read::GONE { gone += 1 } else { spot.bar = Some(read::bar(&g, spot.x.0, cy)) }
                tx.send(Shot { hud: Default::default(), g, r, cy, w: 1, side: None, at: (0, 0) }).unwrap();
                n += 1;
            }
            // 목록이 닫힌 화면 (바탕만)
            let g = scene(&spot, 30);
            for v in [0u8, 30, 200] {
                let e = Rgb::new(g.w, g.h, vec![v; g.w * g.h * 3]);
                assert!(spot.row(&e).or_else(|| spot.sheet(&e)).is_none());
                assert!(!Spot::guess(1, size).open(&e, &mut rd.lock().unwrap()));
            }
            drop(tx);
            j.join().unwrap();
            println!("늦게 찾음 {late}: 화면 {n}장 가운데 고른 줄 없음 {gone}장 · {}개 / 94개", hub.count(1));
            assert!(gone > 25);
            assert_eq!(hub.cat(1, "종교건축물").0, hub.count(1)); // 분류별로도 똑같이 센다
            assert_eq!(hub.count(1), if late { 91 } else { 94 }); // 늦게 찾으면 이미 지나간 앞의 세 줄은 볼 수 없다
        }
    }

    /// 분류 이름을 못 알아보는 PC (2026-12-25 커뮤니티 제보: ↓ 키는 되는데 휠은 안 됨). 제목이 지워졌거나, 바탕이 비쳐 달라지거나, 창이 한 줄 아래에 떠도 휠로 끝까지 읽는다
    #[test]
    fn wheel_without_title() {
        let base = recog::pngio::load_rgb(&std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/list_b.png")).unwrap()).unwrap();
        let (size, r0) = ((1360i64, 768i64), find_row(&base).unwrap());
        let names: Vec<&str> = include_str!("disc.tsv").lines().filter_map(|l| l.split_once("\t종교건축물\t").map(|x| x.1)).collect();
        let mut f = recog::font::Gulim::che(14).unwrap();
        let glyphs: Vec<_> = names.iter().map(|n| f.render(n, 0, 0).unwrap()).collect();
        for (what, dy) in [("없음", 0i64), ("흔들림", 0), ("한 줄 아래", 20)] {
            // 창이 뜨는 자리: 고른 줄이 화면 가운데에서 잰 자리에 온다
            let at = (size.0 / 2 - 339 - r0.x0, size.1 / 2 - 135 - r0.y + dy);
            let scene = |top: usize| {
                let mut g = Rgb::new(size.0 as usize, size.1 as usize, vec![40; (size.0 * size.1 * 3) as usize]);
                for y in 0..base.h {
                    for x in 0..base.w {
                        let mut q = base.px(x, y);
                        let (k, xx) = ((y as i64 - r0.y).div_euclid(ROW_H), x as i64);
                        if (r0.x0..=r0.x1).contains(&xx) && (0..10).contains(&k) {
                            q = if top as i64 + k == 0 { [58, 158, 148] } else { [10, 15, 60] };
                        } else if y as i64 > r0.y - 70 && (y as i64) < r0.y - 38 && what != "한 줄 아래" {
                            q = if what == "없음" || (x / 3 + y / 3 + top) % 3 > 0 { [30, 40, 90] } else { [200, 210, 220] };
                        }
                        let i = ((y as i64 + at.1) * size.0 + x as i64 + at.0) as usize * 3;
                        g.data[i..i + 3].copy_from_slice(&q);
                    }
                }
                for k in 0..10 {
                    let m = &glyphs[top + k];
                    for i in (0..m.w * m.h).filter(|i| m.at(i % m.w, i / m.w) > 100.0) {
                        let i = ((r0.y + at.1 + k as i64 * 20 + 3 + (i / m.w) as i64) * size.0 + r0.x0 + at.0 + 22 + (i % m.w) as i64) as usize * 3;
                        g.data[i..i + 3].copy_from_slice(&[255, 255, 255]);
                    }
                }
                g
            };
            let hub = Arc::new(Hub::new("t".into(), || {}));
            let rd = Arc::new(Mutex::new(Reader::new()));
            let cut = |p: &Spot, g: &Rgb| g.crop(p.part.0, p.part.1, p.part.2, p.part.3);
            let mut spot = Spot::guess(1, size);
            let first = scene(0);
            let part = cut(&spot, &first);
            let (off, r) = ((spot.part.0, spot.part.1), spot.row(&part).unwrap());
            let r = Row { x0: r.x0 + off.0, x1: r.x1 + off.0, y: r.y + off.1 };
            let seen = spot.fit(r, &part, off, &mut rd.lock().unwrap()) || spot.fit(r, &first, (0, 0), &mut rd.lock().unwrap());
            assert_eq!(seen, dy > 0);
            let (tx, rx) = channel();
            let (h2, r2) = (hub.clone(), rd.clone());
            let j = std::thread::spawn(move || reader(h2, r2, rx));
            for top in (0..=84usize).step_by(3) {
                let g = cut(&spot, &scene(top));
                let r = spot.row(&g).or_else(|| spot.sheet(&g)).or_else(|| spot.names(&g, &mut rd.lock().unwrap())).unwrap_or_else(|| panic!("제목 {what}: {top}줄 내린 화면에서 목록을 놓침"));
                let cy = spot.cy.unwrap();
                if r.y != read::GONE { spot.bar = Some(read::bar(&g, spot.x.0, cy)) }
                tx.send(Shot { hud: Default::default(), g, r, cy, w: 1, side: None, at: (0, 0) }).unwrap();
            }
            // 목록이 닫힌 화면은 목록으로 보지 않는다
            for v in [0u8, 40, 230] {
                let e = Rgb::new((spot.part.2 - spot.part.0) as usize, (spot.part.3 - spot.part.1) as usize, vec![v; ((spot.part.2 - spot.part.0) * (spot.part.3 - spot.part.1) * 3) as usize]);
                assert!(spot.row(&e).or_else(|| spot.sheet(&e)).or_else(|| spot.names(&e, &mut rd.lock().unwrap())).is_none());
            }
            drop(tx);
            j.join().unwrap();
            println!("제목 {what}: {}개 / 94개", hub.count(1));
            assert_eq!(hub.count(1), 94, "제목 {what}");
        }
    }

    /// 빨간 네모가 화면 복사에 찍혀도 (화면 배율이 달라 번져도) 고른 줄과 열 줄을 똑같이 읽는다. HUD_OUT 폴더를 주면 그림도 남긴다
    #[test]
    fn red_boxes_do_not_disturb() {
        let load = |f: &str| recog::pngio::load_rgb(&std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(f)).unwrap()).unwrap();
        for (f, size, at) in [("list_a.png", (1600, 900), (438i64, 229i64)), ("list_b.png", (1680, 1050), (478, 303)), ("list_d.png", (1680, 1050), (478, 303)), ("list_e.png", (1680, 1050), (478, 303))] {
            let (img, mut p, mut rd) = (load(f), Spot::guess(1, size), Reader::new());
            let g = img.crop(p.part.0 - at.0, p.part.1 - at.1, p.part.2 - at.0, p.part.3 - at.1);
            let (r, cy) = (p.row(&g).unwrap(), p.cy.unwrap());
            let (pick, t) = rd.read(&g, r).unwrap();
            let list = |l: Vec<(Pick, Row)>| l.into_iter().map(|(p, r)| (p, r.y)).collect::<Vec<_>>();
            let want = (pick, list(rd.others(&g, r, t.unwrap())), read::sheet_key(&g, r, cy));
            assert!(p.clean(g.clone()).data == g.data, "네모가 없으면 그대로 둔다");
            p.bar = Some(read::bar(&g, p.x.0, cy));
            for s in [1.0, 1.25, 1.5, 1.75, 2.0] {
                for ks in [vec![0i64], vec![3], vec![9], vec![1, 2], vec![0, 4, 5, 6], (0..10).collect()] {
                    let rows: Vec<_> = ks.iter().map(|k| (r.x0, r.x1, cy + 52 + k * ROW_H)).collect();
                    let q = cats::red((0, 0), s, &rows).unwrap();
                    let (w, _, t) = q.frame.unwrap();
                    // 배율 s 의 화면 점 (x, y) 가 네모인가
                    let on = |x: i32, y: i32| {
                        let (x, y) = (x - q.x, y - q.y);
                        q.boxes.iter().any(|b| x >= 0 && x < w && y >= b.0 && y < b.1 && (x < t || x >= w - t || y < b.0 + t || y >= b.1 - t))
                    };
                    let mut c = g.clone();
                    for y in 0..g.h {
                        for x in 0..g.w {
                            // 화면 점을 4×4 로 나눠 겹치는 넓이만큼 섞는다
                            let hit = (0..16).filter(|i| on(((x as f64 + (i % 4) as f64 / 4.0 + 0.12) * s) as i32, ((y as f64 + (i / 4) as f64 / 4.0 + 0.12) * s) as i32)).count() as f64 / 16.0 * 0.95;
                            for (k, v) in guide::RED.iter().enumerate() {
                                let i = (y * g.w + x) * 3 + k;
                                c.data[i] = (g.data[i] as f64 * (1.0 - hit) + *v as f64 * hit) as u8;
                            }
                        }
                    }
                    if let (Ok(d), true, true) = (std::env::var("HUD_OUT"), s == 1.0, ks == [3]) {
                        recog::pngio::save_rgb(&std::path::Path::new(&d).join(format!("red-{f}")), &c).unwrap();
                    }
                    let c = p.clean(c);
                    let r2 = p.row(&c).unwrap_or_else(|| panic!("{f} {s} {ks:?} 고른 줄을 놓침"));
                    let (pick, t) = rd.read(&c, r2).unwrap();
                    let got = (pick, list(rd.others(&c, r2, t.unwrap())), read::sheet_key(&c, r, cy));
                    assert!((r2.x0 - r.x0).abs() <= 1 && (r2.x1 - r.x1).abs() <= 1, "{r2:?} {r:?}");
                    assert!(r2.y == r.y && got == want && p.sheet(&c).is_some(), "{f} {s} {ks:?} {:?} {:?}", got.1, want.1);
                }
            }
        }
    }

    /// 가물치 둘(3038 조선, 3313 대만): 클릭해서 읽은 줄만 네모가 없어지고, 목록을 내렸다 와도 그대로다
    #[test]
    fn red_box_until_clicked() {
        let (hub, rd) = (Hub::new("t".into(), || {}), Reader::new());
        assert_eq!((rd.twin(3038), rd.twin(1046), rd.twin(1371), rd.twin(1)), (Some("가물치"), Some("전기메기"), Some("수태고지"), None));
        let cat = "해양생물";
        // 목록: 쉬리, 가물치, 가물치, 황쏘가리, 참종개, 가물치 자리는 1·2
        let list = |top: usize, n: usize, id: &[Option<u32>]| -> Vec<(Pick, Row)> {
            (top..top + n).map(|k| (id[k].map_or(Pick::Same("가물치".into()), Pick::Id), Row { x0: 0, x1: 277, y: (k - top) as i64 * ROW_H })).collect()
        };
        let all = [Some(3036), None, None, Some(3037), Some(3035)];
        let look = |w: u32, l: &[(Pick, Row)], pick: Option<(&Pick, Row)>| twins(&hub, &rd, w, cat, l, pick).iter().map(|b| b.1.y / ROW_H).collect::<Vec<_>>();
        assert_eq!(look(1, &list(0, 5, &all), None), [1, 2]);
        // 둘째 줄을 클릭했는데 설명문이 아직 안 읽힘 → 그대로, 읽힘 → 그 줄만 없어짐
        let mut l = list(0, 5, &all);
        let (_, r) = l.remove(1);
        assert_eq!(look(1, &l, Some((&Pick::Same("가물치".into()), r))), [2, 1]);
        assert_eq!(look(1, &l, Some((&Pick::Id(3038), r))), [2]);
        assert!(!hub.settled(1, cat, "가물치"));
        // 다른 줄로 옮기거나 휠로 내려도 클릭한 줄을 안다
        assert_eq!(look(1, &list(0, 5, &all), None), [2]);
        assert_eq!(look(1, &list(1, 4, &all), None), [1]);
        assert_eq!(look(1, &list(0, 3, &all), None), [2]);
        // 다른 창(캐릭터)은 따로
        assert_eq!(look(2, &list(0, 5, &all), None), [1, 2]);
        // 하나만 발견한 캐릭터: 그 줄을 클릭하면 더 알리지 않는다
        let one = [Some(3036), None, Some(3037)];
        assert_eq!(look(3, &list(0, 3, &one), None), [1]);
        hub.same(3, cat, "가물치", true);
        let mut l = list(0, 3, &one);
        let (_, r) = l.remove(1);
        assert!(look(3, &l, Some((&Pick::Id(3313), r))).is_empty() && look(3, &list(0, 3, &one), None).is_empty());
        cats::clear(&hub, &rd, 3, cat);
        assert!(hub.cat(3, cat).2.is_empty());
        // 이 분류를 게임에 적힌 수만큼 다 읽었으면 네모가 없다
        hub.need(2, cat, 2);
        (1..=2).for_each(|i| hub.put(2, cat, i));
        assert!(look(2, &list(0, 5, &all), None).is_empty());
        // 둘 다 읽었으면 없다. 다음 캐릭터를 누르면 처음부터
        hub.add(1, 3313);
        assert!(look(1, &list(0, 5, &all), None).is_empty());
        hub.next(1);
        assert_eq!(look(1, &list(0, 5, &all), None), [1, 2]);
    }

    /// 도감에 없는 이름이 적힌 줄(고른 줄이든 아니든)만 못 읽은 줄이다. 다 읽은 캡처와 빈 줄에는 없다
    #[test]
    fn red_box_on_unread_rows() {
        let load = |f: &str| recog::pngio::load_rgb(&std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(f)).unwrap()).unwrap();
        let look = |g: &Rgb, rd: &mut Reader| {
            let r = find_row(g).unwrap();
            let (pick, t) = rd.read(g, r).unwrap();
            let mut y: Vec<i64> = unread(g, &rd.others(g, r, t.unwrap()), Some((&pick, r))).iter().map(|q| q.y).collect();
            y.sort();
            (y, r)
        };
        let mut f = recog::font::Gulim::che(14).unwrap();
        for c in ["list_a.png", "list_b.png", "list_c.png", "list_d.png", "list_e.png"] {
            let g = load(c);
            let mut rd = Reader::new(); // 캡처마다 글자 간격이 다르다
            let (y, r) = look(&g, &mut rd);
            assert!(y.is_empty(), "{c} {y:?}");
            // 이름이 없는 줄에 밝은 배경이 비쳐도 못 읽은 줄이 아니다
            for back in 0..4 {
                let mut c2 = g.clone();
                for y in r.y + 1..r.y + 19 {
                    for x in r.x0 + 18..r.x1 - 2 {
                        let i = (y as usize * g.w + x as usize) * 3;
                        let (u, v) = (x - r.x0, y - r.y);
                        let on = match back {
                            0 => u > 60,
                            1 => (u + v * 3) % 90 < 8,
                            2 => (u * 7 + v * 13) % 97 < 3,
                            _ => v > 10,
                        };
                        c2.data[i..i + 3].copy_from_slice(if on { &[225, 235, 240] } else { &[58, 158, 148] });
                    }
                }
                assert!(!read::texty(&c2, r), "{c} 배경 {back}");
            }
            for name in ["새로 나온 이상한 항아리", "모르는 바위"] {
                let m = f.render(name, 0, 0).unwrap();
                // 고른 줄에서 위나 아래로 k 줄
                for k in [0i64, 1, 2] {
                    let k = if r.y + k * ROW_H + ROW_H > g.h as i64 - 40 { -k } else { k };
                    let (mut c2, y0) = (g.clone(), r.y + k * ROW_H);
                    for y in y0 + 1..y0 + 19 {
                        for x in r.x0 + 18..r.x1 - 2 {
                            let i = (y as usize * g.w + x as usize) * 3;
                            c2.data[i..i + 3].copy_from_slice(if k == 0 { &[58, 158, 148] } else { &[10, 15, 60] });
                        }
                    }
                    for i in (0..m.w * m.h).filter(|i| m.at(i % m.w, i / m.w) > 100.0) {
                        let i = ((y0 as usize + 3 + i / m.w) * g.w + r.x0 as usize + 22 + i % m.w) * 3;
                        c2.data[i..i + 3].copy_from_slice(&[255, 255, 255]);
                    }
                    assert_eq!(look(&c2, &mut rd).0, [y0], "{c} {name} {k}");
                }
            }
        }
    }

    /// 등록할 캐릭터를 정하라는 경고: 화면 위쪽 가운데, 목록 창(제목은 높이/2 - 196 부터)과 겹치지 않는다. HUD_OUT 폴더를 주면 그림도 남긴다
    #[test]
    fn asks_above_the_list() {
        for (w, h, s) in [(1024, 768, 1.0), (1280, 720, 1.0), (1600, 900, 1.0), (1920, 1080, 1.0), (2560, 1440, 1.5)] {
            let p = ask_panel((100, 50, 100 + w, 50 + h), s, ASK_MODULE);
            let im = guide::image(&p, s);
            println!("{w}x{h} 경고 {}x{} 위 {}", im.w, im.h, p.y - 50);
            assert!((im.w as i32) < w && p.x == 100 + w / 2);
            assert!(((p.y - 50 + im.h as i32) as f64) < h as f64 / 2.0 - 204.0 * s, "{w}x{h}");
            if let Ok(d) = std::env::var("HUD_OUT") {
                recog::pngio::save_rgb(&std::path::Path::new(&d).join(format!("ask-{w}.png")), &im).unwrap();
            }
        }
    }

    /// 원본 0.6.3 화면: HUD 가 x 722, 가운데 높이 120 에 있었다
    #[test]
    fn hud_place() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/hud.png");
        let r = find_row(&recog::pngio::load_rgb(&std::fs::read(p).unwrap()).unwrap()).unwrap();
        assert!((r.x0 + 698 - 722).abs() <= 1 && (r.y + ROW_H / 2 - 120).abs() <= 1, "{r:?}");
    }

    /// 이 PC에서 화면을 1초에 몇 장 받을 수 있나 (모니터 왼쪽 위 칸을 메모리로만 복사해 본다)
    #[test]
    fn grab_speed() {
        let mut gr = grab::Grab::new();
        let (t, mut n, mut work) = (Instant::now(), 0, 0.0);
        while t.elapsed() < Duration::from_secs(2) {
            let t0 = Instant::now();
            let g = gr.screen(100, 100, 682, 270).unwrap();
            std::hint::black_box(find_row(&g));
            work += t0.elapsed().as_secs_f64();
            n += 1;
            std::thread::sleep(Duration::from_secs_f64(1.0 / FPS).saturating_sub(t0.elapsed()));
        }
        println!("1초에 {:.0}장 · 한 장 {:.2}ms · 모니터 {}Hz", n as f64 / t.elapsed().as_secs_f64(), work * 1000.0 / n as f64, unsafe {
            let dc = windows::Win32::Graphics::Gdi::GetDC(None);
            windows::Win32::Graphics::Gdi::GetDeviceCaps(dc, windows::Win32::Graphics::Gdi::VREFRESH)
        });
    }

    /// 분류 화면이 사라지면 기다리지 않고 바로 목록인지 본다: 목록의 첫 화면에서 바로 알아보고, 분류 화면은 목록으로 보지 않는다
    #[test]
    fn switches_to_the_list_at_once() {
        let load = |f: &str| recog::pngio::load_rgb(&std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(f)).unwrap()).unwrap();
        let (cw, ch) = (1600usize, 900usize);
        let put = |g: &Rgb, ox: i64, oy: i64| {
            let mut c = Rgb::new(cw, ch, vec![30; cw * ch * 3]);
            for y in 0..g.h {
                for x in 0..g.w {
                    let (xx, yy) = (x as i64 + ox, y as i64 + oy);
                    if (0..cw as i64).contains(&xx) && (0..ch as i64).contains(&yy) {
                        let i = (yy as usize * cw + xx as usize) * 3;
                        c.data[i..i + 3].copy_from_slice(&g.px(x, y));
                    }
                }
            }
            c
        };
        let see = |c: &Rgb, rd: &mut Reader| {
            let mut p = Spot::guess(1, (cw as i64, ch as i64));
            let g = c.crop(p.part.0, p.part.1, p.part.2, p.part.3);
            let t = Instant::now();
            let hit = p.open(&g, rd);
            (hit, t.elapsed().as_secs_f64() * 1000.0)
        };
        for f in ["list_a.png", "list_b.png", "list_c.png", "list_d.png"] {
            let g = load(f);
            let mut rd = Reader::new();
            let r = find_row(&g).unwrap();
            let cy = rd.read(&g, r).unwrap().1.unwrap().1;
            let mut rd = Reader::new(); // 처음 보는 이름처럼
            let c = put(&g, cw as i64 / 2 - 339 - r.x0, ch as i64 / 2 - 135 + 9 - 61 - cy);
            let (hit, ms) = see(&c, &mut rd);
            println!("{f} 목록 알아봄 {hit} {ms:.1}ms");
            assert!(hit, "{f}");
        }
        // 분류 화면이 가려진 것과 목록으로 바뀐 것을 가른다
        let rd = Reader::new();
        let mut g = load("cats.png");
        let at = rd.unrep(&g).unwrap();
        for y in at.1 - 2..at.1 + 18 {
            let i = (y as usize * g.w + at.0 as usize - 2) * 3;
            g.data[i..i + 74 * 3].fill(20);
        }
        assert!(rd.cats(&g, at).is_none() && rd.cats_left(&g, at));
        for f in ["list_a.png", "list_b.png", "list_c.png", "list_d.png"] {
            let g = load(f);
            let (mut rd, r) = (Reader::new(), find_row(&g).unwrap()); // 캡처마다 글자 간격이 다르다
            let cy = rd.read(&g, r).unwrap().1.unwrap().1;
            // 분류 화면의 '미보고수' 자리는 목록 첫 줄 왼쪽 끝에서 (451, -18) (2026-12-24 캡처)
            let (ax, ay) = (r.x0 + 451, cy + 52 - 18);
            let c = put(&g, 300, 200);
            for y in -8..=8 {
                for x in -12..=12 {
                    assert!(!rd.cats_left(&c, (300 + ax + x, 200 + ay + y)), "{f} {x} {y}");
                }
            }
        }
        // 분류 화면은 어디에 놓여도 목록이 아니다
        let mut rd = Reader::new();
        for f in ["cats.png", "cats_b.png"] {
            let g = load(f);
            for dy in (-60..=60).step_by(12) {
                for dx in (-60..=60).step_by(20) {
                    let c = put(&g, (cw - g.w) as i64 / 2 + dx, (ch - g.h) as i64 / 2 + dy);
                    assert!(!see(&c, &mut rd).0, "{f} {dx} {dy}");
                }
            }
        }
    }

    /// 화면 배율: 창의 일부만 복사해 줄여도, 창 전체를 줄여서 잘라 낸 것과 한 점도 다르지 않다 (2026-12-24 배율 150% 제보)
    #[test]
    fn scaled_part_equals_whole() {
        for k in [1.25f64, 1.5, 1.75, 2.0] {
            let (dw, dh) = (321usize, 201usize);
            let (w, h) = ((dw as f64 * k).round() as usize, (dh as f64 * k).round() as usize);
            let mut n = 7u32;
            let big = Rgb::new(w, h, (0..w * h * 3).map(|_| { n = n.wrapping_mul(1664525).wrapping_add(1013904223); (n >> 24) as u8 }).collect());
            let whole = capture::resize_lanczos4(&big, dw, dh);
            for (x0, y0, x1, y1) in [(0, 0, 321, 201), (35, 83, 300, 190), (36, 84, 101, 121), (37, 1, 40, 200), (250, 150, 321, 201)] {
                let lo = |v: i64| ((v as f64 * k) as i64 - 6).max(0);
                let hi = |v: i64, m: usize| ((v as f64 * k).ceil() as i64 + 6).min(m as i64);
                let c = big.crop(lo(x0), lo(y0), hi(x1, w), hi(y1, h));
                let g = capture::resize_window(&c, (w, h), (lo(x0) as usize, lo(y0) as usize), (dw, dh), (x0 as usize, y0 as usize, x1 as usize, y1 as usize));
                assert!(g.data == whole.crop(x0, y0, x1, y1).data, "{k}배 {x0},{y0}");
            }
        }
        // 제보자의 캡처(저장소에는 넣지 않음): 어디부터 떼어도 열 줄을 모두 읽는다
        let Ok(f) = std::env::var("DPI_IN") else { return };
        let g = recog::pngio::load_rgb(&std::fs::read(f).unwrap()).unwrap();
        let (w, h) = ((g.w - 2) / 3 * 3, (g.h - 1) / 3 * 3);
        let g = g.crop(2, 1, 2 + w as i64, 1 + h as i64);
        let (dw, dh) = (w * 2 / 3, h * 2 / 3);
        for off in 0..4i64 {
            let (x1, y1) = (dw as i64 - 90, dh as i64 - 20);
            let at = |v: i64| (v as f64 * 1.5).round() as i64;
            let old = capture::resize_lanczos4(&g.crop(at(off), at(off), at(x1), at(y1)), (x1 - off) as usize, (y1 - off) as usize);
            let a = ((off as f64 * 1.5) as i64 - 6).max(0);
            let new = capture::resize_window(&g.crop(a, a, at(x1) + 6, at(y1) + 6), (w, h), (a as usize, a as usize), (dw, dh), (off as usize, off as usize, x1 as usize, y1 as usize));
            let read = |g: &Rgb| {
                let mut rd = Reader::new();
                let Some(r) = find_row(g) else { return (None, 0) };
                let p = rd.read(g, r);
                let n = p.as_ref().and_then(|p| p.1).map_or(0, |t| rd.others(g, r, t).iter().filter(|p| matches!(p.0, Pick::Id(_))).count());
                (p.map(|p| p.0), n)
            };
            let (o, n) = (read(&old), read(&new));
            println!("자리 {off}: 전 {o:?} → 지금 {n:?}");
            assert!(n == (Some(Pick::Id(2466)), 9), "{off}");
        }
    }
}
