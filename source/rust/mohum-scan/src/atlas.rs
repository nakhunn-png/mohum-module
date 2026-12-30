//! 월드 아틀라스: 「입항허가」 창의 지역별 해역·육지 목록을 읽고, 다 읽은 지역·다음 지역·빠진 곳을 안내한다.
//!
//! 자리는 창 아래 '입항 불가 해역을 어둡게 표시' 글자의 오른쪽 끝에서 잰다 (글자 간격이 다른 PC도 오른쪽 끝은 같다).
//! 글자색: 파랑 = 조사 끝, 초록 = 하는 중, 하양 = 안 함 (2026-12-23 사용자). 고른 곳은 목록에서 빠지고 위 칸에만 적힌다.
use crate::guide::{self, Mark, Panel, Side};
use recog::Rgb;
use recog::cv::{Gray, Mask, ncc, trim_mask};
use recog::font::Gulim;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const ANCHOR: &str = "입항 불가 해역을 어둡게 표시";
/// 보통 간격일 때 안내 글자의 폭
const W0: i64 = 193;
/// 안내 글자에서 본 창의 왼쪽·위·오른쪽·아래
const WIN: (i64, i64, i64, i64) = (-75, -355, 519, 30);
const OK: f64 = 0.97;
const ROW: i64 = 20;
const TOP: i64 = -286;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Color {
    Done,
    Doing,
    Todo,
}

/// 펼친 목록 하나: 보이는 줄(못 읽은 줄은 None)과, 맨 위·맨 아래까지 왔는지
#[derive(Debug, Default, PartialEq, Clone)]
pub struct List {
    pub rows: Vec<Option<(u16, Color)>>,
    pub top: bool,
    pub bottom: bool,
}

#[derive(Debug, PartialEq, Clone)]
pub struct View {
    pub region: u16,
    /// 위 칸에 적힌 고른 곳
    pub pick: Option<(u16, Color)>,
    pub list: Option<List>,
    pub regions: Option<List>,
}

pub struct Names {
    pub text: Vec<String>,
    pub tpl: Vec<Vec<Gray>>,
    cache: HashMap<Vec<u8>, (u16, f64)>,
}

fn draw(f: &mut Gulim, s: &str) -> Vec<Gray> {
    [0, 2].into_iter().filter_map(|e| f.render_by(s, |c| if c.is_ascii() { e / 2 } else { e })).collect()
}

impl Names {
    pub fn new(f: &mut Gulim, text: Vec<String>) -> Self {
        Names { tpl: text.iter().map(|t| draw(f, t)).collect(), text, cache: HashMap::new() }
    }

    pub fn best(&mut self, m: &Mask) -> (u16, f64) {
        let mut key = (m.w as u16).to_le_bytes().to_vec();
        key.extend(m.packbits());
        if let Some(b) = self.cache.get(&key) {
            return *b;
        }
        let (g, mut b) = (m.to_gray(), (0, 0.0));
        for (i, t) in self.tpl.iter().enumerate().flat_map(|(i, v)| v.iter().map(move |t| (i, t))) {
            if t.w.abs_diff(g.w) <= 6 {
                let s = ncc(&g, t);
                if s > b.1 {
                    b = (i as u16, s);
                }
            }
        }
        if self.cache.len() > 4000 {
            self.cache.clear();
        }
        self.cache.insert(key, b);
        b
    }
}

pub struct Reader {
    places: Names,
    regions: Names,
    /// 지역마다 게임에 나오는 차례 (빠진 곳의 이름을 알려 주려고). 가 보지 못한 지역은 비어 있다
    order: Vec<Vec<u16>>,
    anchors: Vec<Mask>,
    /// 못 읽은 줄의 그림
    pub bad: Vec<Rgb>,
}

pub fn ink(g: &Rgb) -> Mask {
    Mask { w: g.w, h: g.h, data: g.data.chunks_exact(3).map(|p| p[1] > 140 && p[1].max(p[2]) > 190).collect() }
}

/// 글자 그림 t 가 있는 자리. only 를 주면 그 자리만 본다
fn find(img: &Mask, t: &Mask, only: Option<(i64, i64)>) -> Option<(i64, i64)> {
    if t.w > img.w || t.h > img.h {
        return None;
    }
    let on: Vec<(usize, usize)> = (0..t.h).flat_map(|y| (0..t.w).map(move |x| (x, y))).filter(|(x, y)| t.data[y * t.w + x]).collect();
    let hit = |x0: usize, y0: usize| {
        let mut miss = 0;
        for (x, y) in &on {
            if !img.data[(y0 + y) * img.w + x0 + x] {
                miss += 1;
                if miss > on.len() / 25 {
                    return false;
                }
            }
        }
        let all: usize = (0..t.h).map(|y| img.data[(y0 + y) * img.w + x0..][..t.w].iter().filter(|v| **v).count()).sum();
        all <= on.len() + t.w * t.h / 20
    };
    if let Some((x, y)) = only {
        let fits = x >= 0 && y >= 0 && x as usize + t.w <= img.w && y as usize + t.h <= img.h;
        return (fits && hit(x as usize, y as usize)).then_some((x, y));
    }
    (0..=img.h - t.h).find_map(|y| (0..=img.w - t.w).find(|&x| hit(x, y)).map(|x| (x as i64, y as i64)))
}

/// 스크롤 막대: 밝은 손잡이가 길 [y0, y1) 의 맨 위·맨 아래에 닿았는지. 손잡이가 없으면 둘 다 (한 화면에 다 보임)
fn ends(g: &Rgb, x: i64, y0: i64, y1: i64) -> (bool, bool) {
    if x < 0 || x >= g.w as i64 || y0 < 0 || y1 > g.h as i64 {
        return (false, false);
    }
    let on: Vec<i64> = (y0..y1).filter(|y| g.px(x as usize, *y as usize)[1] > 120).map(|y| y - y0).collect();
    match (on.first(), on.last()) {
        (Some(a), Some(b)) => (*a <= 3, *b >= y1 - y0 - 4),
        _ => (true, true),
    }
}

/// 펼친 목록의 줄 수: 곳이 적으면 목록 창도 짧아진다. 스크롤 막대 아래 화살표(밝은 단추에 까만 ▼)로 안다.
/// 글자 간격이 다른 PC는 화살표가 안내 글자에서 몇 점 비켜나 있어(2026-12-26 사용자 화면: 오른쪽 2, 위 1) 둘레까지 보고, 대신 ▼ 모양을 꼼꼼히 견준다
fn height(g: &Rgb, x: i64, y: i64, max: i64) -> Option<i64> {
    let row = |x: i64, y: i64, w: i64, ok: fn(u8) -> bool| {
        x >= 0 && y >= 0 && x + w <= g.w as i64 && y < g.h as i64 && (x..x + w).all(|x| ok(g.px(x as usize, y as usize)[1]))
    };
    let (dark, light): (fn(u8) -> bool, fn(u8) -> bool) = (|v| v < 60, |v| v > 120);
    // (cx, cy) = ▼ 의 맨 윗줄(까만 점 여섯) 가운데 네 점의 왼쪽
    let arrow = |cx: i64, cy: i64| {
        row(cx, cy, 4, dark) && row(cx - 2, cy, 1, light) && row(cx + 5, cy, 1, light)
            && row(cx + 1, cy + 2, 2, dark) && row(cx - 2, cy + 2, 2, light) && row(cx + 4, cy + 2, 2, light)
            && row(cx - 2, cy - 2, 8, light) && row(cx - 1, cy + 4, 6, light)
    };
    (1..=max).rev().find(|n| (-3..=3).any(|dy| (-4..=4).any(|dx| arrow(x - 2 + dx, y + n * ROW - 4 + dy))))
}

impl Reader {
    pub fn new() -> Self {
        let mut f = Gulim::che(14).expect("굴림 글꼴을 만들 수 없음");
        let (mut places, mut regions, mut lists) = (vec![], vec![], vec![]);
        for l in include_str!("atlas.tsv").lines() {
            let mut c = l.trim_end_matches('\r').split('\t');
            match (c.next(), c.next(), c.next()) {
                (Some("P"), Some(n), _) => places.push(n.to_string()),
                (Some("R"), Some(n), v) => {
                    regions.push(n.to_string());
                    lists.push(v.unwrap_or("").split('|').filter(|s| !s.is_empty()).map(String::from).collect::<Vec<_>>());
                }
                _ => {}
            }
        }
        let id: HashMap<&str, u16> = places.iter().enumerate().map(|(i, n)| (n.as_str(), i as u16)).collect();
        let order = lists.iter().map(|v| v.iter().map(|n| id[n.as_str()]).collect()).collect();
        let anchors = draw(&mut f, ANCHOR).iter().map(|g| trim_mask(&g.gt(100.0)).unwrap()).collect();
        Reader { places: Names::new(&mut f, places), regions: Names::new(&mut f, regions), order, anchors, bad: vec![] }
    }

    pub fn region(&self, i: u16) -> &str {
        &self.regions.text[i as usize]
    }

    pub fn place(&self, i: u16) -> &str {
        &self.places.text[i as usize]
    }

    /// 안내 글자의 자리 (보통 간격으로 바꾼 왼쪽, 위). near 를 주면 거기만 본다
    pub fn locate(&self, g: &Rgb, near: Option<(i64, i64)>) -> Option<(i64, i64)> {
        let m = ink(g);
        self.anchors.iter().find_map(|t| {
            let d = t.w as i64 - W0;
            find(&m, t, near.map(|n| (n.0 - d, n.1))).map(|p| (p.0 + d, p.1))
        })
    }

    fn line(&mut self, g: &Rgb, r: (i64, i64, i64, i64), region: bool) -> Option<Option<(u16, Color)>> {
        let c = g.crop(r.0, r.1, r.2, r.3);
        let m = ink(&c);
        let t = trim_mask(&m)?;
        let (mut done, mut green, mut n) = (0, 0, 0);
        for (p, _) in c.data.chunks_exact(3).zip(&m.data).filter(|x| *x.1) {
            n += 1;
            if p[1] > p[2].saturating_add(30) && p[1] > p[0].saturating_add(30) {
                green += 1;
            } else if p[0] < 190 || p[0] > p[2].saturating_add(60) {
                // 파랑 = 끝, 주황(255,192,128) = 끝내고 다시 조사하는 중이라 역시 끝 (2026-12-23 사용자)
                done += 1;
            }
        }
        let (i, s) = if region { self.regions.best(&t) } else { self.places.best(&t) };
        let color = if green * 2 > n { Color::Doing } else if done * 2 > n { Color::Done } else { Color::Todo };
        Some((s >= OK).then_some((i, color)))
    }

    /// 펼친 목록. 접혀 있으면(지도가 보이면) None
    fn list(&mut self, g: &Rgb, x: (i64, i64), y: i64, max: i64, bar: i64, region: bool) -> Option<List> {
        let n = height(g, bar, y, max).unwrap_or(max);
        let (mut rows, mut full, mut bad) = (vec![], true, vec![]);
        for k in 0..n {
            let r = (x.0, y + k * ROW, x.1, y + k * ROW + ROW);
            if r.0 < 0 || r.1 < 0 || r.2 > g.w as i64 || r.3 > g.h as i64 {
                return None;
            }
            let c = g.crop(r.0, r.1, r.2, r.3);
            // 목록 바탕: 어두운 남색이나 고른 줄의 청록
            let base = c.data.chunks_exact(3).filter(|p| p.iter().all(|v| *v < 120) || (p[0] < 110 && p[1] > 110 && p[1] > p[0].saturating_add(40))).count();
            if base * 100 < c.w * c.h * 60 {
                return None;
            }
            match self.line(g, r, region) {
                None => {
                    full = false;
                    break;
                }
                Some(l) => {
                    if l.is_none() {
                        bad.push(c);
                    }
                    rows.push(l);
                }
            }
        }
        // 어두운 지도를 목록으로 잘못 보지 않게: 절반 넘게 읽혀야 목록이다
        if rows.is_empty() || rows.iter().flatten().count() * 2 < rows.len() {
            return None;
        }
        self.bad.extend(bad);
        let (top, bottom) = if full { ends(g, bar, y + 9, y + n * ROW - 9) } else { (true, true) };
        Some(List { rows, top, bottom })
    }

    /// (ax, ay) = locate 가 준 자리
    pub fn read(&mut self, g: &Rgb, (ax, ay): (i64, i64)) -> Option<View> {
        self.bad.clear();
        let (region, _) = self.line(g, (ax - 36, ay - 313, ax + 134, ay - 295), true)??;
        let pick = self.line(g, (ax + 163, ay - 313, ax + 468, ay - 295), false).flatten();
        let list = self.list(g, (ax + 168, ax + 466), ay + TOP, 8, ax + 481, false);
        let regions = self.list(g, (ax - 32, ax + 130), ay + TOP, 5, ax + 146, true);
        Some(View { region, pick, list, regions })
    }
}

/// 이어서 읽은 줄들. 두 줄이 한 화면에 위아래로 보인 적이 있으면 그 사이에는 빠진 것이 없다
#[derive(Default)]
pub struct Chain {
    next: HashMap<u16, u16>,
    seen: HashSet<u16>,
    /// 고른 적이 있는 곳: 목록에서 빠지므로 이어졌는지 볼 때 뺀다
    picked: HashSet<u16>,
    first: Option<u16>,
    last: Option<u16>,
}

#[derive(Debug, PartialEq)]
pub struct Gap {
    pub after: Option<u16>,
    pub before: u16,
    /// 그 사이에 있어야 하는 곳 (차례를 모르면 비어 있다)
    pub names: Vec<u16>,
}

impl Chain {
    fn pick(&mut self, i: u16) {
        self.seen.insert(i);
        self.picked.insert(i);
    }

    fn add(&mut self, l: &List) {
        let r: Vec<u16> = l.rows.iter().flatten().map(|r| r.0).collect();
        self.seen.extend(&r);
        for w in r.windows(2) {
            self.next.insert(w[0], w[1]);
        }
        if l.top {
            self.first = r.first().copied();
        }
        if l.bottom {
            self.last = r.last().copied();
        }
    }

    /// 맨 위에서 이어진 줄들
    fn walk(&self) -> Vec<u16> {
        let (mut v, mut at) = (vec![], self.first);
        while let Some(i) = at.filter(|i| !v.contains(i)) {
            v.push(i);
            at = if self.last == Some(i) { None } else { self.next.get(&i).copied() };
        }
        v
    }

    pub fn done(&self) -> bool {
        self.last.is_some() && self.walk().last().copied() == self.last
    }

    /// 건너뛴 첫 자리
    pub fn gap(&self, order: &[u16]) -> Option<Gap> {
        if self.done() {
            return None;
        }
        let w = self.walk();
        let heads: HashSet<u16> = self.next.iter().filter(|(k, _)| !w.contains(k)).map(|(_, v)| *v).collect();
        let at = |i: &u16| order.iter().position(|o| o == i).unwrap_or(usize::MAX);
        let before = self.seen.iter().copied().filter(|i| !w.contains(i) && !self.picked.contains(i) && !heads.contains(i)).min_by_key(|i| (at(i), *i))?;
        let (a, b) = (w.last().map_or(Some(0), |i| order.iter().position(|o| o == i).map(|p| p + 1)), at(&before));
        let names = match a {
            Some(a) if a < b && b < order.len() => order[a..b].iter().copied().filter(|i| !self.seen.contains(i)).collect(),
            _ => vec![],
        };
        Some(Gap { after: w.last().copied(), before, names })
    }
}

/// 한 캐릭터의 진행
#[derive(Default)]
pub struct Book {
    pub regions: HashMap<u16, Chain>,
    pub colors: HashMap<u16, Color>,
    avail: Chain,
    pub cur: Option<u16>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Todo,
    Part,
    Gap,
    Done,
    /// 이 캐릭터의 지역 목록에 없음
    Absent,
}

impl Book {
    /// 방금 다 읽은 지역이면 그 번호
    pub fn add(&mut self, v: &View) -> Option<u16> {
        self.cur = Some(v.region);
        self.avail.pick(v.region);
        if let Some(l) = &v.regions {
            self.avail.add(l);
        }
        let c = self.regions.entry(v.region).or_default();
        let old = c.done();
        if let Some(l) = &v.list {
            if let Some((i, k)) = v.pick {
                c.pick(i);
                self.colors.insert(i, k);
            }
            c.add(l);
            self.colors.extend(l.rows.iter().flatten().copied());
        }
        (!old && c.done()).then_some(v.region)
    }

    pub fn state(&self, r: u16, order: &[u16]) -> State {
        match self.regions.get(&r).filter(|c| !c.seen.is_empty()) {
            Some(c) if c.done() => State::Done,
            Some(c) if c.gap(order).is_some() => State::Gap,
            Some(_) => State::Part,
            None if self.avail.done() && !self.avail.seen.contains(&r) => State::Absent,
            None => State::Todo,
        }
    }

    pub fn count(&self, r: u16) -> usize {
        self.regions.get(&r).map_or(0, |c| c.seen.len())
    }

    /// 모험웹에 보낼 것: 곳마다 한 글자 (. 못 봄, 0 안 함, 1 하는 중, 2 끝)
    pub fn code(&self, n: usize) -> String {
        (0..n as u16).map(|i| match self.colors.get(&i) {
            None => '.',
            Some(Color::Todo) => '0',
            Some(Color::Doing) => '1',
            Some(Color::Done) => '2',
        }).collect()
    }

    /// 다음에 볼 지역
    pub fn next(&self, rd: &Reader) -> Option<u16> {
        let todo = |r: &u16| !matches!(self.state(*r, &rd.order[*r as usize]), State::Done | State::Absent);
        self.cur.filter(todo).or_else(|| (0..rd.order.len() as u16).find(todo))
    }

    /// 펼친 지역 목록에서 다음 지역이 있는 줄 (2026-12-23 사용자)
    pub fn here(&self, rd: &Reader, v: &View) -> Option<usize> {
        let (n, l) = (self.next(rd)?, v.regions.as_ref().filter(|_| v.list.is_none())?);
        l.rows.iter().position(|r| r.is_some_and(|r| r.0 == n))
    }
    /// 왼쪽(지역 목록)과 오른쪽(할 일) 안내
    pub fn panels(&self, rd: &Reader, v: &View) -> (Panel, Panel) {
        let next = self.next(rd);
        let st: Vec<(u16, State)> = (0..rd.order.len() as u16).map(|r| (r, self.state(r, &rd.order[r as usize]))).filter(|s| s.1 != State::Absent).collect();
        let done = st.iter().filter(|s| s.1 == State::Done).count();
        let mut l = Panel { side: Side::Left, ..Default::default() };
        l.title(&format!("월드 아틀라스 {done}/{}", st.len()));
        for (r, s) in &st {
            let (mark, tail) = match s {
                State::Done => (Mark::Done, format!("{}곳", self.count(*r))),
                State::Gap => (Mark::Gap, "빠짐".into()),
                _ if next == Some(*r) => (Mark::Now, if self.cur == next { "지금" } else { "다음" }.into()),
                State::Part => (Mark::Part, "덜 읽음".into()),
                _ => (Mark::Todo, String::new()),
            };
            l.row(mark, rd.region(*r), &tail);
        }

        let mut p = Panel { side: Side::Right, ..Default::default() };
        let here = v.region;
        let go = |p: &mut Panel| match next {
            None => p.text(Mark::Done, "모든 지역을 다 읽었어요!"),
            Some(n) => {
                p.text(Mark::Todo, "왼쪽 [변경]에서 고르세요");
                p.text(Mark::Now, &format!("▶ {}", rd.region(n)));
                p.text(Mark::Todo, "고르고 나서");
                p.text(Mark::Todo, "마우스 휠로 스크롤하세요");
                p.wheel = Some(true);
                if self.avail.seen.contains(&n) || !rd.order[n as usize].is_empty() {
                    return;
                }
                p.text(Mark::Todo, "없으면 지역 목록을");
                p.text(Mark::Todo, "맨 아래까지 내려 주세요");
            }
        };
        let s = self.state(here, &rd.order[here as usize]);
        if v.regions.is_some() && v.list.is_none() {
            go(&mut p);
        } else if s == State::Done {
            p.title(&format!("{} 다 읽었어요", rd.region(here)));
            go(&mut p);
        } else if v.list.is_none() {
            p.title(rd.region(here));
            p.text(Mark::Todo, "오른쪽 [변경]을 눌러 목록을 펼쳐 주세요");
        } else if let Some(g) = self.regions[&here].gap(&rd.order[here as usize]) {
            p.wheel = Some(false);
            p.title("빠진 곳이 있어요");
            for i in g.names.iter().take(10) {
                p.text(Mark::Gap, rd.place(*i));
            }
            if g.names.len() > 10 {
                p.text(Mark::Gap, &format!("그 밖에 {}곳", g.names.len() - 10));
            }
            if g.names.is_empty() {
                p.text(Mark::Gap, &match g.after {
                    Some(a) => format!("{} 와 {} 사이", rd.place(a), rd.place(g.before)),
                    None => format!("{} 위쪽", rd.place(g.before)),
                });
            }
            p.text(Mark::Todo, "휠을 위로 돌려 주세요");
        } else {
            p.wheel = Some(true);
            p.title("휠을 아래로");
            p.text(Mark::Todo, "맨 아래까지 돌려 주세요");
        }
        (l, p)
    }
}

/// 지역 목록 k 번째 줄을 두르는 테두리. (ax, ay) = locate 가 준 자리, x·y 는 게임 화면 안쪽의 화면 점. 선은 글자를 읽는 칸(ax-32..ax+130)의 좌우와 줄 사이 빈칸에만 놓인다
fn frame(k: usize, (ax, ay): (i64, i64), s: f64) -> Panel {
    let px = |v: i64| (v as f64 * s).round() as i32;
    let y = ay + TOP + k as i64 * ROW;
    let (x0, y0, x1, y1) = (px(ax - 36), px(y - 2), px(ax + 134), px(y + ROW + 2));
    Panel { side: Side::Right, x: x0, y: y0, scale: s, frame: Some((x1 - x0, y1 - y0, px(2).max(2))), ..Default::default() }
}

/// 게임 화면에서 창을 찾아 따라간다
pub struct Watch {
    rd: Reader,
    /// 게임 화면 안쪽에서 안내 글자의 자리
    at: Option<(i64, i64)>,
    lost: Option<Instant>,
    last: Option<u16>,
    books: HashMap<u32, (u32, Book)>,
    saved: HashSet<Vec<u8>>,
}

impl Watch {
    pub fn new() -> Self {
        Watch { rd: Reader::new(), at: None, lost: None, last: None, books: HashMap::new(), saved: HashSet::new() }
    }

    pub fn on(&self) -> bool {
        self.at.is_some()
    }

    pub fn close(&mut self) {
        if self.at.take().is_some() {
            guide::set(Default::default());
        }
        (self.lost, self.last) = (None, None);
    }

    /// 창은 늘 게임 화면 가운데에 뜬다: 그 자리만 잠깐 본다
    pub fn guess(&mut self, gr: &mut crate::grab::Grab, h: capture::Hwnd, size: (i64, i64)) -> bool {
        let (x, y) = (size.0 / 2 - 221, size.1 / 2 + 94);
        let part = (x - 40, y - 4, x + W0 + 10, y + 24);
        let Some(g) = gr.client(h, Some(part)) else { return false };
        if part.0 >= 0 {
            self.at = self.rd.locate(&g, Some((40, 4))).map(|_| (x, y));
        }
        self.opened(size)
    }

    /// 화면 전체에서 찾기
    pub fn search(&mut self, g: &Rgb) -> bool {
        self.at = self.rd.locate(g, None);
        self.opened((g.w as i64, g.h as i64))
    }

    fn opened(&self, size: (i64, i64)) -> bool {
        if let Some(a) = self.at {
            crate::log(&format!("[입항허가 창 찾음] 자리 {},{} · 화면 {}x{}", a.0, a.1, size.0, size.1));
        }
        self.at.is_some()
    }

    /// 창이 떠 있는 동안 한 장씩. 다음 캐릭터를 누르면 turn 이 바뀐다
    pub fn step(&mut self, gr: &mut crate::grab::Grab, h: capture::Hwnd, s: f64, size: (i64, i64), w: u32, hub: &crate::link::Hub) {
        let Some((ax, ay)) = self.at else { return };
        let part = ((ax + WIN.0).max(0), (ay + WIN.1).max(0), (ax + WIN.2).min(size.0), (ay + WIN.3).min(size.1));
        let near = (ax - part.0, ay - part.1);
        let Some(g) = gr.client(h, Some(part)).filter(|g| self.rd.locate(g, Some(near)).is_some()) else {
            if self.lost.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(300) {
                self.close();
            }
            return;
        };
        self.lost = None;
        let Some(v) = self.rd.read(&g, near) else { return };
        for b in std::mem::take(&mut self.rd.bad) {
            // 줄이 바뀌는 순간의 그림일 수도 있지만, 이름표에 없는 곳을 찾으려면 남겨야 한다
            if self.saved.len() < 60 && self.saved.insert(ink(&b).packbits()) {
                crate::log(&format!("[못 읽음] 월드 아틀라스 · {}", self.rd.region(v.region)));
                crate::save_miss(1000 + self.saved.len(), &b);
            }
        }
        // 지역이 바뀌는 순간에 앞 지역의 목록을 새 지역 것으로 적지 않게 한 장 더 본다
        if self.last.replace(v.region) != Some(v.region) {
            return;
        }
        let turn = hub.turn(w);
        let e = self.books.entry(w).or_default();
        if e.0 != turn {
            *e = (turn, Book::default());
        }
        let b = &mut e.1;
        if let Some(r) = b.add(&v) {
            let c = &b.regions[&r];
            let n = |k: Color| c.seen.iter().filter(|i| b.colors.get(i) == Some(&k)).count();
            crate::log(&format!("[월드 아틀라스] {} {}곳 다 읽음 (끝 {} · 하는 중 {} · 안 함 {}) · 지금까지 서로 다른 {}곳", self.rd.region(r), c.seen.len(), n(Color::Done), n(Color::Doing), n(Color::Todo), b.colors.len()));
            // 차례표에 없는 곳은 이름을 남겨 두어 표를 채우는 데 쓴다
            if c.seen.iter().any(|i| !self.rd.order[r as usize].contains(i)) {
                let l: Vec<&str> = c.walk().iter().map(|i| self.rd.place(*i)).collect();
                crate::log(&format!("[월드 아틀라스 이름] {}: {}", self.rd.region(r), l.join("|")));
            }
        }
        if !b.colors.is_empty() {
            hub.atlas(w, turn, b.code(self.rd.places.text.len()));
            let n = |f: fn(State) -> bool| (0..self.rd.order.len() as u16).filter(|r| f(b.state(*r, &self.rd.order[*r as usize]))).count();
            hub.region(w, (n(|s| s == State::Done), n(|s| s != State::Absent)));
        }
        let (mut l, mut r) = b.panels(&self.rd, &v);
        let o = capture::client_rect_screen(h);
        let px = |v: i64| (v as f64 * s).round() as i32;
        for (p, x) in [(&mut l, ax + WIN.0 - 8), (&mut r, ax + WIN.2 + 8)] {
            (p.x, p.y, p.scale) = (o.0 + px(x), o.1 + px(ay + WIN.1), s);
        }
        // 다음 지역이 펼친 목록에 보이면 그 줄에 테두리를 두른다
        let tag = b.here(&self.rd, &v).map(|k| {
            let p = frame(k, (ax, ay), s);
            Panel { x: o.0 + p.x, y: o.1 + p.y, ..p }
        });
        guide::set([Some(l), Some(r), tag]);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn load(f: &str) -> Rgb {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(f);
        recog::pngio::load_rgb(&std::fs::read(p).unwrap()).unwrap()
    }

    fn view(rd: &mut Reader, g: &Rgb) -> View {
        let at = rd.locate(g, None).expect("창");
        rd.read(g, at).expect("지역")
    }

    fn names(rd: &Reader, v: &View) -> Vec<String> {
        v.list.as_ref().unwrap().rows.iter().map(|r| r.map_or("?".into(), |r| format!("{}{}", rd.place(r.0), ["=끝", "=중", ""][r.1 as usize]))).collect()
    }

    #[test]
    fn table() {
        let rd = Reader::new();
        assert_eq!((rd.places.text.len(), rd.regions.text.len()), (298, 18));
        assert_eq!(rd.order.iter().flatten().collect::<HashSet<_>>().len(), 260);
        // 모든 이름이 두 간격 모두 자기 자신으로 읽힌다
        let mut rd = rd;
        for n in [&mut rd.places, &mut rd.regions] {
            for i in 0..n.text.len() {
                for k in 0..2 {
                    let m = trim_mask(&n.tpl[i][k].gt(100.0)).unwrap();
                    assert_eq!(n.best(&m).0 as usize, i, "{}", n.text[i]);
                }
            }
        }
    }

    /// 사용자 캡처 4장: 간격 둘, 파랑·하양, 위 칸의 초록
    #[test]
    fn reads_captures() {
        let mut rd = Reader::new();
        let v = view(&mut rd, &load("atlas_a.png"));
        assert_eq!((rd.region(v.region), v.pick, &v.regions), ("유럽 서부", None, &None));
        assert_eq!(names(&rd, &v), ["북그린란드섬 앞바다", "비스케이만=끝", "리그리아 해=끝", "카나리아 앞바다", "지브롤터 해협", "남그린란드섬 앞바다", "래브라도 해", "발레아레스제도 앞바다=끝"]);
        assert!(v.list.as_ref().unwrap().top && !v.list.as_ref().unwrap().bottom);
        let v = view(&mut rd, &load("atlas_b.png"));
        assert_eq!(rd.region(v.region), "유럽 동부");
        assert_eq!(names(&rd, &v), ["메소포타미아 유역", "이오니아 해=끝", "흑해=끝", "아드리아 해=끝", "동 지중해=끝", "나일강 중부", "나폴리 근교", "흑해 북동쪽 해안"]);
        assert!(v.list.as_ref().unwrap().top && !v.list.as_ref().unwrap().bottom);
        let v = view(&mut rd, &load("atlas_c.png"));
        let p = v.pick.unwrap();
        assert_eq!((rd.region(v.region), rd.place(p.0), p.1), ("유럽 북부", "유틀란드 반도 앞바다", Color::Doing));
        assert!(v.list.as_ref().unwrap().top);
        // 가운데쯤 내린 목록
        let v = view(&mut rd, &load("atlas_d.png"));
        assert!(!v.list.as_ref().unwrap().top && !v.list.as_ref().unwrap().bottom);
        assert_eq!(names(&rd, &v)[6], "북미 대륙 동쪽 연안=끝");
    }

    /// 주황 글씨(재조사)는 끝으로 읽는다 (2026-12-23 사용자 화면)
    #[test]
    fn reads_resurvey() {
        let mut rd = Reader::new();
        let v = view(&mut rd, &load("atlas_h.png"));
        let p = v.pick.unwrap();
        assert_eq!((rd.region(v.region), rd.place(p.0), p.1), ("유럽 서부", "아프리카 북서쪽 해안", Color::Done));
        assert_eq!(names(&rd, &v), ["티레니아 해=끝", "북대서양=끝", "북동대서양=끝", "제노바 북서쪽=끝", "트리폴리 동쪽=끝", "비스케이만 남쪽 해안=끝", "모로코 서쪽 해안=끝", "튀니스 서쪽=끝"]);
    }

    /// 글자 간격이 넓은 다른 PC(QHD 모니터, 게임 1280×768)의 세 줄·네 줄 목록: 화살표가 비켜나 있어 목록이 접힌 줄 알았다 (2026-12-26 사용자 화면)
    #[test]
    fn reads_short_list_elsewhere() {
        if let Ok(d) = std::env::var("CUT_IN") {
            for (a, b, (x, y)) in [("alaska", "atlas_j", (233, 0)), ("eura", "atlas_k", (236, 7))] {
                let g = recog::pngio::load_rgb(&std::fs::read(format!("{d}/{a}.png")).unwrap()).unwrap();
                let mut c = g.crop(x, y, x + 590, y + 386);
                // 창 가장자리에 비친 게임 화면(다른 유저의 이름)은 지운다
                for (y, x) in (150..320).flat_map(|y| (0..38).chain(552..590).map(move |x| (y, x))) {
                    let i = (y * c.w + x) * 3;
                    c.data[i..i + 3].copy_from_slice(&[40, 40, 120]);
                }
                recog::pngio::save_rgb(&std::path::Path::new(&d).join(format!("{b}.png")), &c).unwrap();
            }
        }
        let mut rd = Reader::new();
        let mut b = Book::default();
        for (f, r, want) in [("atlas_j.png", "알래스카", vec!["북극제도 앞바다", "보퍼트 해", "배로우 곶 앞바다"]), ("atlas_k.png", "유라시아 북부", vec!["라프테프 해", "동 카라해", "서 카라해", "시베리아 지방"])] {
            let g = std::env::var("CUT_IN").map_or_else(|_| load(f), |d| recog::pngio::load_rgb(&std::fs::read(format!("{d}/{f}")).unwrap()).unwrap());
            let v = view(&mut rd, &g);
            println!("{f} {v:?}");
            let l = v.list.as_ref().expect("목록");
            assert_eq!((rd.region(v.region), l.rows.iter().map(|r| rd.place(r.unwrap().0)).collect::<Vec<_>>()), (r, want));
            assert!(l.top && l.bottom && v.regions.is_none());
            assert_eq!(b.add(&v), Some(v.region));
        }
    }

    /// 짧은 목록의 화살표가 어느 쪽으로 조금 비켜나도 알아보고, 목록이 접힌 지도에서는 찾지 않는다
    #[test]
    fn height_near() {
        let rd = Reader::new();
        for (f, n) in [("atlas_e.png", 6), ("atlas_f.png", 3), ("atlas_g.png", 4)] {
            let g = load(f);
            let (ax, ay) = rd.locate(&g, None).unwrap();
            for (dx, dy) in [(0, 0), (2, -1), (-2, 1), (-3, -2), (3, 2)] {
                assert_eq!(height(&g, ax + 481 + dx, ay + TOP + dy, 8), Some(n), "{f} {dx} {dy}");
            }
            // 화살표를 지우면 지도에서 다른 것을 화살표로 보지 않는다
            let mut c = g.clone();
            let y = ay + TOP + n * ROW;
            for (y, x) in (y - 10..y + 5).flat_map(|y| (ax + 470..ax + 492).map(move |x| (y, x))) {
                let i = (y as usize * c.w + x as usize) * 3;
                c.data[i..i + 3].fill(230);
            }
            assert_eq!(height(&c, ax + 481, ay + TOP, 8), None, "{f}");
        }
    }

    /// 6줄뿐인 짧은 목록 (2026-12-23 사용자 화면)
    #[test]
    fn reads_short_list() {
        let mut rd = Reader::new();
        let v = view(&mut rd, &load("atlas_e.png"));
        assert_eq!(rd.region(v.region), "북미 서해안");
        assert_eq!(names(&rd, &v), ["알렉산더 제도 앞바다", "캘리포니아 만", "북동태평양", "샌프란시스코 앞바다", "알래스카 만", "북미 대륙 서해안"]);
        let mut b = Book::default();
        assert_eq!(b.add(&v), Some(v.region));
        assert_eq!(b.count(v.region), 6);
        let text = rd.places.text.clone();
        let (code, at) = (b.code(298), |n: &str| text.iter().position(|p| p == n).unwrap());
        assert!(code.len() == 298 && code.matches('.').count() == 292 && code.as_bytes()[at("북동태평양")] == b'0');
        for (f, r, want) in [("atlas_f.png", "알래스카", vec!["북극제도 앞바다", "보퍼트 해", "배로우 곶 앞바다"]), ("atlas_g.png", "유라시아 북부", vec!["라프테프 해=끝", "동 카라해=끝", "서 카라해=끝", "시베리아 지방=끝"])] {
            let v = view(&mut rd, &load(f));
            assert_eq!((rd.region(v.region), names(&rd, &v)), (r, want.iter().map(|s| s.to_string()).collect()));
            assert_eq!(b.add(&v), Some(v.region));
        }
        assert_eq!(b.code(298).as_bytes()[at("시베리아 지방")], b'2');
    }

    /// 지역 목록 (사용자 캡처를 창 그림에 얹음). 고른 지역은 목록에서 빠진다
    #[test]
    fn reads_regions() {
        let mut rd = Reader::new();
        let (mut g, r) = (load("atlas_a.png"), load("atlas_r.png"));
        for y in 0..r.h {
            for x in 0..r.w {
                let i = ((y + 10) * g.w + x + 20) * 3;
                g.data[i..i + 3].copy_from_slice(&r.px(x, y));
            }
        }
        let v = view(&mut rd, &g);
        let l = v.regions.unwrap();
        assert_eq!(l.rows.iter().map(|r| rd.region(r.unwrap().0)).collect::<Vec<_>>(), ["유럽 북부", "유럽 동부", "아프리카 서부", "아프리카 남부", "아프리카 동부-인도"]);
        assert!(l.top && !l.bottom);
    }

    /// 다음 지역 줄 짚기 (2026-12-23 사용자 화면: 맨 아래까지 내린 지역 목록)
    #[test]
    fn points_at_next_region() {
        let (mut rd, g) = (Reader::new(), load("atlas_i.png"));
        // 캡처 오른쪽이 잘려 있어 안내 글자의 앞부분(120px)만으로 locate 와 같은 자리를 잰다
        let m = ink(&g);
        let at = rd.anchors.iter().find_map(|a| {
            let head = Mask { w: 120, h: a.h, data: a.data.chunks_exact(a.w).flat_map(|r| r[..120].iter().copied()).collect() };
            find(&m, &head, None).map(|p| (p.0 + a.w as i64 - W0, p.1))
        }).expect("안내 글자");
        let l = rd.list(&g, (at.0 - 32, at.0 + 130), at.1 + TOP, 5, at.0 + 146, true).expect("지역 목록");
        println!("자리 {at:?}");
        let id = |n: &str| rd.regions.text.iter().position(|t| t == n).unwrap() as u16;
        assert_eq!(l.rows.iter().map(|r| rd.region(r.unwrap().0)).collect::<Vec<_>>(), ["유라시아 북부", "유라시아 극동부", "북미 서해안", "캐나다", "알래스카"]);
        let mut v = View { region: id("유럽 극북부"), pick: None, list: None, regions: Some(l) };
        let mut b = Book::default();
        assert!(b.here(&rd, &v).is_none(), "다음 지역이 안 보이면 짚지 않는다");
        let done = |b: &mut Book, r: u16| {
            let c = b.regions.entry(r).or_default();
            c.add(&List { rows: vec![Some((0, Color::Todo))], top: true, bottom: true });
        };
        for r in (0..18).filter(|r| !["북미 서해안", "캐나다", "알래스카", "유라시아 북부", "유라시아 극동부"].contains(&rd.region(*r))) {
            done(&mut b, r);
        }
        for (n, row) in [("북미 서해안", 2), ("알래스카", 4)] {
            assert_eq!((b.next(&rd), b.here(&rd, &v)), (Some(id(n)), Some(row)));
            done(&mut b, id(n));
        }
        // 테두리는 화면 복사에도 찍힌다: 어느 줄에 둘러도, 화면 배율이 달라도 다섯 줄이 그대로 읽혀야 한다
        let want = v.regions.clone().unwrap();
        for s in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let big = if s == 1.0 { g.clone() } else { capture::resize_lanczos4(&g, (g.w as f64 * s).round() as usize, (g.h as f64 * s).round() as usize) };
            for k in 0..5 {
                let (mut o, p) = (big.clone(), frame(k, at, s));
                let (w, h, t) = p.frame.unwrap();
                for y in 0..h {
                    for x in 0..w {
                        if x < t || y < t || x >= w - t || y >= h - t {
                            let i = ((p.y + y) as usize * o.w + (p.x + x) as usize) * 3;
                            // 창이 살짝 비치는 만큼(242/255) 섞는다
                            for (c, f) in guide::FRAME.iter().enumerate() {
                                o.data[i + c] = ((*f as u32 * 242 + o.data[i + c] as u32 * 13) / 255) as u8;
                            }
                        }
                    }
                }
                if let Ok(d) = std::env::var("FRAME_OUT") {
                    recog::pngio::save_rgb(&std::path::Path::new(&d).join(format!("frame-{s}-{k}.png")), &o).unwrap();
                }
                let o = if s == 1.0 { o } else { capture::resize_lanczos4(&o, g.w, g.h) };
                let l = rd.list(&o, (at.0 - 32, at.0 + 130), at.1 + TOP, 5, at.0 + 146, true);
                assert_eq!(l.map(|l| l.rows.iter().map(|r| r.map(|r| r.0)).collect::<Vec<_>>()), Some(want.rows.iter().map(|r| r.map(|r| r.0)).collect()), "배율 {s} · {k}번째 줄");
            }
        }
        v.list = Some(List::default());
        assert!(b.here(&rd, &v).is_none());
    }

    /// 목록을 top 번째 줄부터 그린 화면
    fn scene(rd: &Reader, base: &Rgb, region: u16, top: usize) -> Rgb {
        let (mut g, (ax, ay), o) = (base.clone(), (75usize, 371usize), &rd.order[region as usize]);
        let mut fill = |x0: usize, y0: usize, x1: usize, y1: usize, c: [u8; 3]| {
            for y in y0..y1 {
                for x in x0..x1 {
                    g.data[(y * 594 + x) * 3..][..3].copy_from_slice(&c);
                }
            }
        };
        fill(ax - 36, ay - 313, ax + 134, ay - 295, [10, 15, 30]);
        // 8줄보다 적으면 목록 창이 짧고 그 아래로 지도가 보인다
        let end = ay - 286 + o.len().min(8) * 20;
        fill(ax + 160, ay - 286, ax + 490, ay - 126, [225, 205, 160]);
        fill(ax + 168, ay - 286, ax + 466, end, [20, 25, 40]);
        fill(ax + 478, ay - 277, ax + 485, end - 9, if o.len() > 8 { [0, 0, 0] } else { [130, 155, 175] });
        // 아래 화살표 단추: 진짜 캡처(atlas_f)와 같은 자리·모양의 ▼
        fill(ax + 474, end - 9, ax + 487, end + 4, [130, 155, 175]);
        for k in 0..3 {
            fill(ax + 478 + k, end - 4 + k, ax + 484 - k, end - 3 + k, [0, 0, 0]);
        }
        if o.len() > 8 {
            let len = 20.0 + 122.0 * 8.0 / o.len() as f64;
            let y = (142.0 - len) * top as f64 / (o.len() - 8) as f64;
            fill(ax + 478, ay - 277 + y.round() as usize, ax + 485, ay - 277 + (y + len).round() as usize - 1, [130, 155, 175]);
        }
        let mut put = |t: &Gray, x0: usize, y0: usize| {
            for y in 0..t.h {
                for x in 0..t.w {
                    if t.at(x, y) > 100.0 {
                        g.data[((y0 + y) * 594 + x0 + x) * 3..][..3].fill(255);
                    }
                }
            }
        };
        put(&rd.regions.tpl[region as usize][0], ax - 32, ay - 310);
        for (k, i) in o[top..].iter().take(8).enumerate() {
            put(&rd.places.tpl[*i as usize][0], ax + 170, ay - 284 + k * 20);
        }
        g
    }

    /// 휠로 끝까지: 천천히 내리면 빠짐이 없고, 건너뛰면 어디가 빠졌는지 알고, 다시 올리면 채워진다
    #[test]
    fn scrolls_every_region() {
        let mut rd = Reader::new();
        let (base, mut b) = (load("atlas_a.png"), Book::default());
        let known: Vec<u16> = (0..rd.order.len() as u16).filter(|r| !rd.order[*r as usize].is_empty()).collect();
        assert_eq!(known.len(), 16);
        for &r in &known {
            assert_eq!(b.next(&rd), Some(r), "다음 지역");
            let end = rd.order[r as usize].len().saturating_sub(8);
            let mut told = false;
            for top in (0..=end).step_by(3).chain([end]) {
                let g = scene(&rd, &base, r, top); let v = view(&mut rd, &g);
                assert_eq!(rd.region(v.region), rd.region(r));
                let l = v.list.as_ref().unwrap();
                assert_eq!((l.top, l.bottom, l.rows.iter().flatten().count()), (top == 0, top == end, 8.min(rd.order[r as usize].len())), "{} {top}", rd.region(r));
                told |= b.add(&v).is_some();
                assert_eq!(b.regions[&r].gap(&rd.order[r as usize]), None);
            }
            assert!(told && b.state(r, &[]) == State::Done && b.count(r) == rd.order[r as usize].len());
        }
        assert_eq!(b.colors.len(), 260);

        // 유럽 동부(39곳): 맨 위 → 20번째 줄로 건너뜀
        let (r, mut b) = (known.iter().copied().find(|r| rd.region(*r) == "유럽 동부").unwrap(), Book::default());
        let o = rd.order[r as usize].clone();
        for top in [0, 20, 31] {
            let g = scene(&rd, &base, r, top); let v = view(&mut rd, &g);
            b.add(&v);
        }
        let gap = b.regions[&r].gap(&o).unwrap();
        assert_eq!((gap.after, gap.before, gap.names.as_slice()), (Some(o[7]), o[20], &o[8..20]));
        assert_eq!(b.state(r, &o), State::Gap);
        for top in [24, 13, 6] {
            let g = scene(&rd, &base, r, top); let v = view(&mut rd, &g);
            b.add(&v);
        }
        assert_eq!((b.state(r, &o), b.count(r)), (State::Done, 39));
    }

    /// 하는 중인 곳은 목록에 없어도 빠진 것이 아니다. 지역 목록을 끝까지 보면 없는 지역은 안내하지 않는다
    #[test]
    fn picked_and_absent() {
        let rd = Reader::new();
        let row = |v: &[u16], top, bottom| Some(List { rows: v.iter().map(|i| Some((*i, Color::Todo))).collect(), top, bottom });
        let (r, mut b) = (0u16, Book::default());
        let o = rd.order[0].clone();
        b.add(&View { region: r, pick: None, list: row(&o[..8], true, false), regions: None });
        let rest: Vec<u16> = o.iter().copied().filter(|i| *i != o[3]).collect();
        b.add(&View { region: r, pick: Some((o[3], Color::Doing)), list: row(&rest[..8], true, false), regions: None });
        assert_eq!(b.regions[&r].gap(&o), None);
        b.add(&View { region: r, pick: None, list: row(&rest[4..], false, true), regions: None });
        assert_eq!((b.state(r, &o), b.count(r)), (State::Done, o.len()));
        assert_eq!(b.state(17, &[]), State::Todo);
        b.add(&View { region: r, pick: None, list: None, regions: row(&[1, 2, 3, 4, 5], true, false) });
        b.add(&View { region: r, pick: None, list: None, regions: row(&[4, 5, 6, 7, 8], false, true) });
        assert_eq!((b.state(17, &[]), b.state(6, &[]), b.next(&rd)), (State::Absent, State::Todo, Some(1)));
    }

    /// 안내 그림. HUD_OUT 폴더를 주면 창 그림 옆에 붙여 남긴다
    #[test]
    fn panels_look() {
        let mut rd = Reader::new();
        let base = load("atlas_a.png");
        let mut b = Book::default();
        let out = |n: &str, g: &Rgb, l: &Panel, r: &Panel| {
            let (a, c) = (guide::image(l, 1.0), guide::image(r, 1.0));
            println!("{n}: 왼쪽 {}x{} 오른쪽 {}x{}", a.w, a.h, c.w, c.h);
            assert!(a.w < 260 && c.w < 330 && a.h < 480);
            if let Ok(d) = std::env::var("HUD_OUT") {
                let (w, h) = (a.w + g.w + c.w + 16, g.h.max(a.h).max(c.h));
                let mut o = Rgb::new(w, h, vec![70; w * h * 3]);
                for (im, x0) in [(&a, 0), (g, a.w + 8), (&c, a.w + g.w + 16)] {
                    for y in 0..im.h {
                        o.data[(y * w + x0) * 3..][..im.w * 3].copy_from_slice(&im.data[y * im.w * 3..][..im.w * 3]);
                    }
                }
                recog::pngio::save_rgb(&std::path::Path::new(&d).join(format!("{n}.png")), &o).unwrap();
            }
        };
        let show = |n: &str, b: &mut Book, rd: &mut Reader, r: u16, top: usize| {
            let g = scene(rd, &base, r, top);
            let v = view(rd, &g);
            b.add(&v);
            b.add(&v);
            let (l, p) = b.panels(rd, &v);
            out(n, &g, &l, &p);
        };
        show("1-start", &mut b, &mut rd, 0, 0);
        show("x", &mut b, &mut rd, 0, 6);
        show("x", &mut b, &mut rd, 0, 12);
        show("2-done", &mut b, &mut rd, 0, 16);
        show("x", &mut b, &mut rd, 2, 0);
        show("3-gap", &mut b, &mut rd, 2, 14);
        // 지역 목록을 펼친 첫 화면: 어느 지역이 다음이어도 휠 그림이 나오고 폭을 넘지 않는다 (2026-12-24 사용자)
        let (mut g, r) = (base.clone(), load("atlas_r.png"));
        for y in 0..r.h {
            let i = ((y + 10) * g.w + 20) * 3;
            g.data[i..i + r.w * 3].copy_from_slice(&r.data[y * r.w * 3..][..r.w * 3]);
        }
        let mut v = view(&mut rd, &g);
        v.list = None; // 바탕으로 쓴 그림에는 옆 목록이 남아 있다
        assert!(v.regions.is_some());
        for r in 0..rd.order.len() as u16 {
            let b = Book { cur: Some(r), ..Default::default() };
            let (l, p) = b.panels(&rd, &v);
            assert!(p.wheel == Some(true));
            out(&format!("4-region{r}"), &g, &l, &p);
        }
    }

    /// 게임 화면(1600×900) 가운데에 뜬 창: 2026-12-23 실제 게임에서 안내 글자가 579,544 에 있었다. 발견물 목록으로 잘못 보지 않는다
    #[test]
    fn finds_in_full_screen() {
        let (rd, g) = (Reader::new(), load("atlas_a.png"));
        let mut c = Rgb::new(1600, 900, vec![90; 1600 * 900 * 3]);
        for y in 0..g.h {
            c.data[((y + 173) * 1600 + 504) * 3..][..g.w * 3].copy_from_slice(&g.data[y * g.w * 3..][..g.w * 3]);
        }
        let t = Instant::now();
        assert_eq!(rd.locate(&c, None), Some((579, 544)));
        println!("전체 화면에서 {:.1}ms", t.elapsed().as_secs_f64() * 1000.0);
        assert_eq!((1600 / 2 - 221, 900 / 2 + 94), (579, 544));
        for f in ["list_a.png", "list_b.png", "cats.png", "top_a.png"] {
            assert_eq!(rd.locate(&load(f), None), None, "{f}");
        }
    }

    #[test]
    fn speed() {
        let mut rd = Reader::new();
        let g = load("atlas_b.png");
        let at = rd.locate(&g, None).unwrap();
        rd.read(&g, at);
        let t = Instant::now();
        for _ in 0..50 {
            rd.locate(&g, Some(at)).unwrap();
            rd.read(&g, at).unwrap();
        }
        let ms = t.elapsed().as_secs_f64() * 20.0;
        println!("한 장 {ms:.2}ms");
        assert!(ms < 15.0);
    }
}
