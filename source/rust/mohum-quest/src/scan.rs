//! 게임이 맨 앞 창일 때만 화면 가운데를 1초에 열두 번 보고, 확인 창과 퀘스트 창을 읽는다.
//! 화면만 읽는다: 게임 파일·메모리를 건드리지 않고 키·마우스도 보내지 않는다 (퀘스트는 사용자가 누른다)
use super::book::{Book, Line};
use super::grab::Grab;
use super::head::{self, Head, Kind};
use super::map::Map;
use super::panel::{self, Show, View};
use super::read::{BOXES, Info, Reader, title_mask};
use super::track::{Got, Track};
use super::{COUNT, HUD_ON, SLOW, beside, log, now, refresh};
use capture::Hwnd;
use recog::Rgb;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// 가운데에서 보는 칸 (퀘스트 창 727×397 과 지도 창이 다 들어간다)
const PART: (i64, i64) = (860, 520);

/// 지도의 한 조각: 확인 창이 닫힌 뒤에도 그대로면 「아니오」를 누른 것
struct Patch {
    at: (i64, i64),
    im: Rgb,
    /// 확인 창이 마지막으로 보인 때
    t: f64,
}

/// 「예」를 눌러도 지도가 잠깐 남을 수 있어서, 이만큼(초) 넘게 그대로일 때만 「아니오」로 본다
const STAY: f64 = 3.0;
/// 「예」를 누른 뒤 퀘스트 창이 열릴 때까지 HUD 를 남겨 두는 시간(초)
const HOLD: f64 = 6.0;

/// 게임 창 하나의 상태. 창을 여러 개 켜 두면 창마다 따로 기억한다
#[derive(Default)]
struct State {
    tr: Track,
    map: Option<Patch>,
    /// 같은 화면을 두 번 이어서 보아야 적는다 (글자가 바뀌는 중인 화면을 피한다)
    last: Option<(usize, String)>,
    open: bool,
    told: Option<usize>,
    /// HUD 의 빨간 줄
    note: String,
    /// 지금 창의 퀘스트가 어느 칸의 것인지 모름
    unknown: bool,
    /// 지역을 고르는 지도가 떠 있음 (확인 창은 아직 없음)
    pick: bool,
    /// HUD 를 띄울 때: 지도, 확인 창, 「예」를 누르고 기다리는 동안, 퀘스트 창 (2026-12-27 사용자)
    show: bool,
    /// 고른 퀘스트의 이름과 그 선행·후행·도착지 (Watch::info 일 때만)
    name: Option<String>,
    info: Option<Info>,
}

fn patch(g: &Rgb, (x, y): (i64, i64)) -> Rgb {
    g.crop(x - 230, y + 40, x - 150, y + 100)
}

fn same(a: &Rgb, b: &Rgb) -> bool {
    a.w == b.w && a.h == b.h && !a.data.is_empty() && a.data.iter().zip(&b.data).map(|(p, q)| p.abs_diff(*q) as u64).sum::<u64>() < 12 * a.data.len() as u64
}

pub struct Watch {
    pub rd: Reader,
    pub book: Book,
    map: Map,
    s: State,
    /// 지금 보는 창과, 다른 창들의 상태
    win: isize,
    rest: HashMap<isize, State>,
    missed: Vec<Vec<u8>>,
    /// 지금 화면의 맨 위 제목. 목적지별 알선의 목록만 적는다 (2026-12-28 사용자)
    pub head: Kind,
    /// 보통 퀘스트 창에서도 고른 퀘스트의 선행·후행·도착지를 HUD 에 보인다 (모듈만, 2026-12-28 사용자)
    pub info: bool,
}

impl Watch {
    pub fn new(rd: Reader, book: Book) -> Self {
        Watch { rd, book, map: Map::new(), s: State::default(), win: 0, rest: HashMap::new(), missed: vec![], head: Kind::Unknown, info: false }
    }

    /// 앞에 있는 게임 창이 바뀌었으면 그 창의 상태로 바꾼다
    pub fn turn(&mut self, win: isize) {
        if win != self.win {
            let old = std::mem::replace(&mut self.s, self.rest.remove(&win).unwrap_or_default());
            self.rest.insert(std::mem::replace(&mut self.win, win), old);
        }
    }

    /// 지금 HUD 에 보일 것
    pub fn view(&self) -> View {
        let (dest, quests) = if self.s.unknown || (self.s.pick && !self.s.tr.armed()) { (None, vec![]) } else { self.s.tr.now() };
        let lost = self.s.open && self.head == Kind::Dest && dest.is_none();
        let plain = self.info && self.s.open && dest.is_none() && !lost;
        // 목적지를 모른다는 말은 보통 퀘스트 창에서는 필요 없다. 못 읽었다는 말만 남긴다
        let note = if lost || (plain && self.s.name.is_some()) { String::new() } else { self.s.note.clone() };
        View { dest: dest.map(|i| BOXES[i]), quests, note, info: self.s.info.clone(), plain, lost }
    }

    /// 화면 하나를 본다
    pub fn step(&mut self, g: &Rgb, t: f64) {
        self.look(g, t);
        self.s.show = self.s.open || self.s.pick || (self.s.tr.armed() && self.s.map.as_ref().is_some_and(|m| t - m.t < HOLD));
    }

    fn look(&mut self, g: &Rgb, t: f64) {
        self.s.pick = false;
        if let Some((of, at)) = self.rd.dialog(g) {
            if self.s.told != Some(of) {
                self.s.told = Some(of);
                log(&format!("[확인 창] {}", BOXES[of]));
            }
            self.s.tr.dialog(of, t);
            self.s.map = Some(Patch { at, im: patch(g, at), t });
            self.s.last = None;
            self.s.note.clear();
            self.s.unknown = false;
            return;
        }
        self.s.told = None;
        self.s.tr.tick(t);
        let Some(at) = self.rd.label(g) else {
            if std::mem::take(&mut self.s.open) {
                self.s.tr.closed();
                self.s.note.clear();
                self.s.unknown = false;
            }
            (self.s.name, self.s.info) = (None, None);
            self.s.last = None;
            self.s.pick = self.map.seen(g, t);
            if let Some(m) = &self.s.map {
                if self.s.tr.armed() && t - m.t > STAY && same(&patch(g, m.at), &m.im) {
                    log("[아니오] 지도가 그대로 떠 있음");
                    self.s.tr.refused();
                    self.s.map = None;
                }
            }
            return;
        };
        self.s.open = true;
        self.s.map = None;
        let q = self.rd.quest(g, at);
        if self.info {
            // 같은 이름을 두 번 이어서 읽었을 때 (글자가 바뀌는 중인 화면을 피한다)
            if q.name != self.s.name {
                self.s.info = None;
                self.s.name = q.name.clone();
            } else if let (Some(n), None) = (&q.name, &self.s.info) {
                self.s.info = self.rd.info(n, q.office.as_deref());
            }
        }
        if self.head == Kind::Plain {
            self.s.tr.forget();
            self.s.unknown = true;
        }
        // 상인·해양 조합의 의뢰는 모험웹에 없다
        if q.office.as_ref().is_some_and(|o| !o.ends_with("모험가조합")) {
            self.s.note = "모험가조합 퀘스트만 적어요".into();
            return;
        }
        let Some(no) = q.no else { return };
        let Some(name) = q.name else {
            self.s.last = None;
            self.miss(g, at, no);
            self.s.note = format!("{no}번 이름을 못 읽었어요");
            return;
        };
        if self.s.last.as_ref() != Some(&(no, name.clone())) {
            self.s.last = Some((no, name));
            return;
        }
        // 이미 받은 퀘스트는 어느 칸으로 뽑아도 나온다 (2026-12-28 사용자)
        if self.rd.taken(g, at, no) {
            self.s.tr.taken(t);
            self.s.unknown = self.head == Kind::Plain;
            self.s.note = format!("{no}. {name} (이미 받은 퀘스트라 안 적음)");
            return;
        }
        if self.head != Kind::Dest {
            self.s.unknown = true;
            self.s.note = if self.head == Kind::Plain { format!("{no}. {name} (목적지별 알선이 아니라 안 적음)") } else { format!("{no}. {name} (창 제목을 못 읽어 안 적음)") };
            return;
        }
        let got = self.s.tr.quest(no, &name, t);
        self.s.unknown = got == Got::Unknown;
        self.s.note.clear();
        match got {
            Got::New(of, _) => {
                let ids = self.rd.which(&name, q.office.as_deref()).iter().map(|q| q.id).collect::<Vec<_>>().join(",");
                let l = Line { time: now(), of: BOXES[of].into(), office: q.office.unwrap_or_default(), name: name.clone(), ids };
                log(&format!("[적음] {} · {no}번 {name}", BOXES[of]));
                let saved = self.book.add(l, &self.rd);
                COUNT.store(self.book.quests(), Ordering::SeqCst);
                refresh();
                if let Err(e) = saved {
                    log(&format!("[오류] 저장 못 함: {e}"));
                    self.s.note = "저장하지 못했어요. 기록 파일을 닫아 주세요".into();
                }
            }
            Got::Old(..) => {}
            Got::Unknown => self.s.note = format!("{no}. {name} (목적지를 몰라 안 적음)"),
        }
    }

    /// 못 읽은 이름은 그림으로 남긴다 (같은 것은 한 번만)
    fn miss(&mut self, g: &Rgb, at: (i64, i64), no: usize) {
        let Some(m) = title_mask(g, at) else { return };
        let k = m.packbits();
        if self.missed.len() >= 200 || self.missed.contains(&k) {
            return;
        }
        self.missed.push(k);
        let d = beside("못 읽은 퀘스트");
        let _ = std::fs::create_dir_all(&d);
        let f = format!("{} {no}번.png", now().replace(':', "-"));
        log(&format!("[못 읽음] {f}"));
        let _ = recog::pngio::save_rgb(&d.join(f), &g.crop(at.0 - 20, at.1 - 66, at.0 + 340, at.1 + 40));
    }
}

/// skip: 지금은 볼 필요가 없는 창 (바다에 있음)
pub fn run(mut w: Watch, find: impl Fn() -> Vec<Hwnd>, mut skip: impl FnMut(Hwnd) -> bool) {
    let mut gr = Grab::new();
    let heads = Head::new();
    let mut odd = false; // 못 읽은 제목을 남겼나
    let t0 = Instant::now();
    let (mut wins, mut seen, mut full): (Vec<Hwnd>, Option<Instant>, Option<Instant>) = (vec![], None, None);
    // 창이 가운데에 없는 PC에서는 화면 전체에서 찾은 자리로 옮긴다 (가운데에서 비켜난 거리)
    let mut off = (0i64, 0i64);
    let mut hit = Instant::now();
    loop {
        let start = Instant::now();
        if seen.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            wins = find();
            seen = Some(start);
        }
        let h = capture::foreground();
        if !wins.contains(&h) || skip(h) {
            panel::set(None);
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        let s = capture::dpi_scale(h);
        let (cw, ch) = capture::client_size(h);
        let (cw, ch) = ((cw as f64 / s).round() as i64, (ch as f64 / s).round() as i64);
        let x0 = (cw / 2 + off.0 - PART.0 / 2).clamp(0, (cw - PART.0).max(0));
        let y0 = (ch / 2 + off.1 - PART.1 / 2).clamp(0, (ch - PART.1).max(0));
        if let Some(g) = gr.client(h, Some((x0, y0, x0 + PART.0, y0 + PART.1))) {
            w.turn(h);
            // 제목은 퀘스트 창이 떠 있거나 뜰 때만 본다
            w.head = Kind::Unknown;
            if let Some(p) = (w.s.open || w.s.tr.busy()).then(|| gr.client(h, Some((0, 0, head::SIZE.0, head::SIZE.1)))).flatten() {
                w.head = heads.read(&p);
                if w.head == Kind::Unknown && w.s.open && w.s.tr.busy() && !std::mem::replace(&mut odd, true) {
                    log("[제목 못 읽음] 퀘스트 창의 제목을 알아보지 못했다");
                    let _ = std::fs::create_dir_all(beside("못 읽은 퀘스트"));
                    let _ = recog::pngio::save_rgb(&beside("못 읽은 퀘스트").join("제목.png"), &p);
                }
            }
            w.step(&g, t0.elapsed().as_secs_f64());
            if w.s.show || w.s.tr.armed() {
                hit = Instant::now();
            } else if hit.elapsed() > Duration::from_secs(1) && full.is_none_or(|t| t.elapsed() > Duration::from_millis(if SLOW.load(Ordering::SeqCst) { 5000 } else { 1500 })) {
                full = Some(Instant::now());
                if let Some((x, y)) = gr.client(h, None).and_then(|g| w.rd.label(&g).or_else(|| w.rd.dialog(&g).map(|d| d.1))) {
                    // 이름표와 '소비하여' 는 창 가운데에서 왼쪽 위에 있다
                    off = (x + 160 - cw / 2, y + 100 - ch / 2);
                    log(&format!("[창 자리] 가운데에서 {},{} · 화면 {cw}x{ch}", off.0, off.1));
                }
            }
            // 지역을 고를 때부터 퀘스트 창(727점 폭)을 닫을 때까지 그 오른쪽에 띄운다 (사용자)
            let o = capture::client_rect_screen(h);
            let px = |v: i64| (v as f64 * s).round() as i32;
            let (cx, cy) = (cw / 2 + off.0, ch / 2 + off.1);
            let view = w.view();
            panel::set((w.s.show && HUD_ON.load(Ordering::SeqCst) && !view.lines().is_empty()).then(|| Show { view, right: o.0 + px(cx + 368), left: o.0 + px(cx - 368), top: o.1 + px((cy - 198).max(0)), scale: s }));
        }
        // 확인 창은 금방 지나간다 (2026-12-28 사용자): 지도가 떠 있으면 자주 본다.
        // 「스캔 속도 줄이기」: 지도도 확인 창도 퀘스트 창도 5초 넘게 없었으면 1초에 네 번
        let nap = if w.s.pick { 25 } else if SLOW.load(Ordering::SeqCst) && hit.elapsed() > Duration::from_secs(5) { 250 } else { 83 };
        std::thread::sleep(Duration::from_millis(nap).saturating_sub(start.elapsed()).max(Duration::from_millis(15)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recog::pngio::load_rgb;

    /// 860×520 검은 화면 가운데에 캡처를 놓는다
    fn on(png: &[u8]) -> Rgb {
        let p = load_rgb(png).unwrap();
        let mut g = Rgb::new(860, 520, vec![0; 860 * 520 * 3]);
        let (x0, y0) = ((860 - p.w) / 2, (520 - p.h) / 2);
        for y in 0..p.h {
            let o = ((y0 + y) * 860 + x0) * 3;
            g.data[o..o + p.w * 3].copy_from_slice(&p.data[y * p.w * 3..][..p.w * 3]);
        }
        g
    }

    /// 사용자의 두 캡처를 차례로 보여 주면 한 줄이 적힌다. 「아니오」면 적지 않는다
    #[test]
    fn two_captures_make_a_line() {
        let dir = std::env::temp_dir().join(format!("mohum-quest-scan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (d, q, black) = (on(include_bytes!("../tests/dialog.png")), on(include_bytes!("../tests/quest.png")), Rgb::new(860, 520, vec![0; 860 * 520 * 3]));
        let mut w = Watch::new(Reader::new(), Book::open(dir.clone()));
        w.head = Kind::Dest;
        w.step(&q, 0.0);
        w.step(&q, 0.1);
        assert!(w.s.open);
        assert!(w.view().dest.is_none() && w.view().lost); // 확인 창을 못 본 채 연 창
        w.step(&black, 0.5);
        assert!(!w.s.show); // HUD 가 사라진다
        w.step(&d, 1.0);
        assert!(w.s.show);
        // 확인 창 자리만 지운 지도 = 「아니오」
        let mut no = d.clone();
        for y in 200..330 {
            let o = (y * 860 + 300) * 3;
            no.data[o..o + 270 * 3].fill(90);
        }
        w.step(&no, 1.1);
        assert!(w.s.tr.armed()); // 막 닫혔을 때는 아직 모른다
        w.step(&no, 4.2);
        assert!(!w.s.tr.armed());
        assert!(w.s.show && w.view() == View::default()); // 다시 고르는 중
        w.step(&q, 5.0);
        w.step(&q, 5.1);
        assert!(w.view().dest.is_none() && w.view().lines()[0].0 == "목적지가 인식되지 않았습니다.");
        assert!(w.book.lines.is_empty());
        w.step(&black, 6.0);
        w.step(&d, 7.0);
        assert_eq!(w.view(), View { dest: Some("동아프리카"), ..Default::default() }); // 고르자마자 보인다
        // 다른 게임 창으로 갔다 오면 그 창의 퀘스트에는 붙지 않는다
        w.turn(2);
        w.step(&q, 7.2);
        w.step(&q, 7.3);
        assert!(w.view().dest.is_none());
        w.turn(0);
        w.step(&no, 7.5);
        w.step(&black, 7.8);
        assert!(w.s.show); // 「예」를 누르고 기다리는 동안
        w.step(&q, 8.0);
        w.step(&q, 8.1);
        let v = View { dest: Some("동아프리카"), quests: vec![(6, "공작 목장 계획".into())], ..Default::default() };
        assert_eq!(w.view(), v);
        w.step(&q, 8.2);
        w.step(&black, 8.3);
        assert_eq!(w.view(), v); // 창을 닫아도 남는다
        assert!(!w.s.show);
        assert_eq!(w.book.lines.len(), 1);
        assert_eq!((w.book.lines[0].of.as_str(), w.book.lines[0].ids.as_str(), w.book.lines[0].office.as_str()), ("동아프리카", "q3756", "마르세이유 모험가조합"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 이미 받은 퀘스트는 적지 않고, 그 다음에 본 것은 고른 칸으로 적는다
    #[test]
    fn leaves_out_a_taken_quest() {
        let dir = std::env::temp_dir().join(format!("mohum-quest-taken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (d, k, q) = (on(include_bytes!("../tests/dialog.png")), on(include_bytes!("../tests/taken.png")), on(include_bytes!("../tests/quest.png")));
        let mut w = Watch::new(Reader::new(), Book::open(dir.clone()));
        w.head = Kind::Dest;
        w.step(&d, 0.0);
        for i in 1..5 {
            w.step(&k, i as f64);
        }
        assert!(w.book.lines.is_empty());
        assert_eq!(w.view().dest, Some("동아프리카"));
        assert!(w.view().note.contains("이미 받은"));
        let f = on(include_bytes!("../tests/full.png"));
        w.step(&f, 4.5);
        w.step(&f, 4.6);
        assert!(w.book.lines.is_empty() && w.view().note.contains("이미 받은"));
        w.step(&q, 5.0);
        w.step(&q, 5.1);
        assert_eq!(w.book.lines.iter().map(|l| (l.of.as_str(), l.name.as_str())).collect::<Vec<_>>(), [("동아프리카", "공작 목장 계획")]);
        assert!(w.view().note.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 목적지별로 뽑은 뒤 내 퀘스트창을 열어도 HUD 가 뜨지 않고 적지도 않는다. 받는 창을 다시 열면 이어서 읽는다
    #[test]
    fn my_quests_show_nothing() {
        let dir = std::env::temp_dir().join(format!("mohum-quest-mine-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (d, q, mine) = (on(include_bytes!("../tests/dialog.png")), on(include_bytes!("../tests/quest.png")), on(include_bytes!("../tests/mine.png")));
        let mut w = Watch::new(Reader::new(), Book::open(dir.clone()));
        w.head = Kind::Dest;
        w.info = true;
        for (g, t) in [(&d, 0.0), (&q, 1.0), (&q, 1.1)] {
            w.step(g, t);
        }
        assert_eq!(w.book.lines.len(), 1);
        for t in 2..6 {
            w.step(&mine, t as f64);
            assert_eq!(w.book.lines.len(), 1);
            assert!(!w.s.show && w.view().info.is_none());
        }
        w.step(&q, 7.0);
        w.step(&q, 7.1);
        assert!(w.s.show && w.view().dest == Some("동아프리카"));
        assert_eq!(w.book.lines.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 목적지별로 뽑은 뒤 보통 알선으로 바꾸면, 무엇이 같든 얼마나 빠르든 적지 않는다 (2026-12-28 사용자)
    #[test]
    fn a_plain_list_is_never_written() {
        let (d, q, l, k, black) = (on(include_bytes!("../tests/dialog.png")), on(include_bytes!("../tests/quest.png")), on(include_bytes!("../tests/limit.png")), on(include_bytes!("../tests/taken.png")), Rgb::new(860, 520, vec![0; 860 * 520 * 3]));
        let dir = std::env::temp_dir().join(format!("mohum-quest-list-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut w = Watch::new(Reader::new(), Book::open(dir.clone()));
        w.info = true;
        let mut t = 0.0;
        let mut go = |w: &mut Watch, h: Kind, l: &[&Rgb]| {
            w.head = h;
            for g in l {
                t += 0.1;
                w.step(g, t);
            }
        };
        // 받은 퀘스트만 보고 닫은 뒤 / 「의뢰 없음」 뒤 바로 보통 알선
        go(&mut w, Kind::Dest, &[&d, &black, &k, &k, &black]);
        go(&mut w, Kind::Plain, &[&q, &q, &q, &black]);
        go(&mut w, Kind::Unknown, &[&d, &black]);
        go(&mut w, Kind::Plain, &[&q, &q, &q]);
        assert!(w.book.lines.is_empty() && w.s.show && w.view().plain && !w.view().lost && w.view().dest.is_none());
        go(&mut w, Kind::Plain, &[&k, &k]);
        assert!(w.view().dest.is_none());
        // 같은 번호에 같은 퀘스트가 또 나와도 (6번은 이미 적힌 것, 3번은 새것)
        go(&mut w, Kind::Dest, &[&black, &d, &black, &q, &q, &black]);
        assert_eq!(w.book.lines.len(), 1);
        go(&mut w, Kind::Plain, &[&q, &q, &l, &l]);
        assert_eq!(w.book.lines.len(), 1);
        // 제목을 못 읽은 화면은 적지 않지만 목적지를 잊지도 않는다
        go(&mut w, Kind::Unknown, &[&black, &d, &black, &q, &q]);
        assert_eq!(w.book.lines.len(), 1);
        go(&mut w, Kind::Dest, &[&q, &q, &l, &l]);
        assert_eq!(w.book.lines.len(), 3);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 모듈: 목적지별 알선이 아니어도 고른 퀘스트의 선행·후행·도착지만 보인다
    #[test]
    fn shows_links_in_a_plain_window() {
        let mut w = Watch::new(Reader::new(), Book::open(std::env::temp_dir().join("mohum-quest-plain")));
        w.info = true;
        let q = on(include_bytes!("../tests/quest.png"));
        w.step(&q, 0.0);
        assert!(w.view().lines().is_empty()); // 아직 한 번만 읽음
        w.step(&q, 0.1);
        w.step(&q, 0.2);
        let v = w.view();
        println!("{:?}", v.lines());
        assert!(w.s.show && v.plain && v.lines().len() == 4 && v.info == w.rd.info("공작 목장 계획", Some("마르세이유 모험가조합")) && v.info.is_some());
        assert!(w.book.lines.is_empty());
        w.step(&on(include_bytes!("../tests/limit.png")), 0.3);
        w.step(&on(include_bytes!("../tests/limit.png")), 0.4);
        assert_eq!(w.view().info, w.rd.info("모험가 조합의 고충", Some("마르세이유 모험가조합")));
        w.step(&Rgb::new(860, 520, vec![0; 860 * 520 * 3]), 0.5);
        assert!(!w.s.show && w.view().info.is_none());
    }

    /// 지도는 자리가 밀려도, 그림 하나가 가려져도, 조금 뭉개져도 알아본다. 다른 화면은 지도가 아니다
    #[test]
    fn knows_the_map() {
        let d = on(include_bytes!("../tests/dialog.png"));
        let mut moved = Rgb::new(860, 520, vec![0; 860 * 520 * 3]);
        for y in 0..500 {
            let (a, b) = ((y + 20) * 860 * 3, y * 860 * 3);
            moved.data[b + 90..b + 860 * 3].copy_from_slice(&d.data[a..a + 860 * 3 - 90]);
        }
        let hide = |i: usize| {
            let (x, y) = [(75, 240), (252, 75), (608, 140)][i];
            let mut g = d.clone();
            for y in y..y + 36 {
                let o = ((64 + y) * 860 + 92 + x) * 3;
                g.data[o..o + 36 * 3].fill(200);
            }
            g
        };
        let mut soft = d.clone();
        for i in 3..soft.data.len() - 3 {
            soft.data[i] = ((d.data[i - 3] as u32 + d.data[i] as u32 * 2 + d.data[i + 3] as u32) / 4) as u8;
        }
        for (n, g) in [&d, &moved, &hide(0), &hide(1), &hide(2), &soft].iter().enumerate() {
            assert!(Map::new().seen(g, 0.0), "{n}");
        }
        let mut back = d.clone();
        back.data.reverse();
        for g in [&back, &on(include_bytes!("../tests/quest.png")), &on(include_bytes!("../tests/limit.png")), &Rgb::new(860, 520, vec![190; 860 * 520 * 3])] {
            assert!(!Map::new().seen(g, 0.0));
        }
    }

    /// 한 화면을 보는 데 걸리는 시간
    #[test]
    fn quick_enough() {
        let dir = std::env::temp_dir().join("mohum-quest-none");
        let mut w = Watch::new(Reader::new(), Book::open(dir));
        let mut noise = on(include_bytes!("../tests/dialog.png"));
        noise.data.reverse(); // 아무것도 없는 복잡한 화면
        // 실제처럼 1초에 열두 번씩 2초 동안
        let t = Instant::now();
        for i in 0..24 {
            w.step(&noise, i as f64 / 12.0);
        }
        let ms = t.elapsed().as_secs_f64() * 1000.0 / 24.0;
        let t = Instant::now();
        for i in 0..24 {
            w.map.seen(&noise, 10.0 + i as f64);
        }
        println!("한 화면 {ms:.1}ms, 그 가운데 지도 찾기 한 번 {:.1}ms", t.elapsed().as_secs_f64() * 1000.0 / 24.0);
        assert!(ms < 40.0, "{ms}");
    }
}
