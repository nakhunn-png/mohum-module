//! 발견물 목록 창 읽기 (그림 → 발견물 번호).
//!
//! 창 크기·글자 간격이 PC마다 달라서 화면의 정해진 자리를 읽지 않는다. 고른 줄(청록 띠)을 찾고 나머지는 거기서 잰다:
//! 줄 간격 20px, 제목은 첫 줄에서 61px 위, 설명문은 이름에서 476px 오른쪽 (2026-12-23 창 크기·글자 간격이 다른 캡처 3장에서 같음).
use crate::cats::{self, View};
use recog::Rgb;
use recog::cv::{Gray, Mask, ncc, trim_mask};
use recog::font::Gulim;
use recog::names::NameMatcher;
use std::collections::{BTreeSet, HashMap};

pub const ROW_H: i64 = 20;
const ROWS: i64 = 10;
const ROW_MIN_W: usize = 250; // 청록 띠의 최소 폭 (실제 280)
const TEXT_DX: i64 = 18; // 띠 왼쪽 끝 → 이름 칸 (앞의 카드 그림은 뺀다)
const TITLE_DY: i64 = 61;
/// 마우스 휠로 내리면 고른 줄이 화면 밖으로 나간다. 그때 쓰는 '고른 줄 없음' 자리
pub const GONE: i64 = -1000;
/// '미보고수' 글자의 왼쪽 위 → 맨 아래 망원경 그림 바로 오른쪽
const TOTAL_DX: i64 = -124;
const TOTAL_DY: i64 = 202;
const DESC_DX: i64 = 472; // 이름 왼쪽 끝 → 설명문 칸
/// 글자 사이 추가 간격(px): 게임이 한글을 2px, 숫자·괄호·빈칸을 1px 더 띄워 그리는 PC가 있다
const SPACINGS: [i32; 2] = [0, 2];
const NAME_OK: f64 = 0.97; // 간격이 맞으면 1.0 이 나온다
/// 이 폭보다 긴 글자는 칸(약 255px)에 걸려 끝이 잘린 것일 수 있다
const CLIP_W: usize = 215;

/// 이름이 같은 발견물을 가리는 설명문 낱말 (번호, 낱말들). 게임 설명문에 있고 상대 설명문에는 없는 말
const WORDS: &[(u32, [&str; 3])] = &[
    (1284, ["안젤리코", "원근법", "경건한"]),
    (1285, ["필리포", "리피", "보티첼리"]),
    (1287, ["시모네", "마르티니", "대규모"]),
    (1288, ["신앙심", "수도승려", "안젤리코"]),
    (1371, ["다빈치", "레오나르도", "원근법"]),
    (1302, ["바사리", "천정화", "문필가"]),
    (2060, ["미켈란젤로", "프레스코", "지옥"]),
    (1318, ["복제가", "제자도", "협상"]),
    (1379, ["오리지널", "서로", "건네지지"]),
    (1369, ["티치아노", "거대한", "여성"]),
    (2903, ["루벤스", "생애", "천국"]),
    (2061, ["로마에서", "천벌", "고통"]),
    (2063, ["트로이", "아테네", "목숨"]),
    (1266, ["치밀", "바빌론", "공구"]),
    (1267, ["붉은색", "분노", "강렬"]),
    (2129, ["회색", "식물", "한적한"]),
    (3486, ["북미", "갈색", "새빨간"]),
    (3038, ["조선반도", "수초", "육식계"]),
    (3313, ["대만", "식용", "약용"]),
    (3260, ["유충", "섭취", "체내"]),
    (3261, ["수컷", "독성", "흉내"]),
    (1776, ["따개비", "완만", "죽은"]),
    (2005, ["대왕고래", "꼬리", "암회색"]),
    (1046, ["전기뱀장어", "뇌신", "고대"]),
    (2880, ["발전하는", "원통형", "담수"]),
];

#[derive(Debug, PartialEq, Clone)]
pub enum Pick {
    /// 읽은 발견물 번호
    Id(u32),
    /// 이름은 읽었는데 어느 발견물인지 못 가림
    Same(String),
    /// 이름을 못 읽음 (제일 비슷한 이름, 점수)
    Unknown(String, f64),
}

/// 고른 줄: 청록 띠의 왼쪽·오른쪽 끝과 위
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Row {
    pub x0: i64,
    pub x1: i64,
    pub y: i64,
}

/// 위쪽 안내글로 본 화면
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Banner {
    List,
    Cats,
}

struct Set {
    names: NameMatcher,
    cats: NameMatcher,
    words: HashMap<u32, Vec<Mask>>,
    banner: Vec<(Banner, Gray)>,
    /// 분류 창 오른쪽의 '미보고수' 글자
    unrep: Mask,
}

pub struct Reader {
    cat: HashMap<u32, &'static str>,
    title: HashMap<u32, &'static str>,
    ids: HashMap<String, BTreeSet<u32>>,
    sets: Vec<Set>,
    digits: Vec<Mask>,
    /// 이 PC의 글자 간격 (SPACINGS 번호). 이름이 또렷이 맞으면 정해진다
    spacing: Option<usize>,
    cache: HashMap<Vec<u8>, (String, f64)>,
}

// 안의 GDI 글꼴 도구는 한 번에 한 스레드만 쓴다 (main.rs 에서 Mutex 로 나눠 쓴다)
unsafe impl Send for Reader {}

fn teal([r, g, b]: [u8; 3]) -> bool {
    r < 110 && g > 110 && b > 100 && g > r.saturating_add(40)
}

/// 이름 글자: 흰색 또는 하늘색(128,255,255 = 아직 보고하지 않은 발견물). 바탕은 청록(58,158,148)이나 어두운 남색
fn ink(g: &Rgb) -> Mask {
    Mask { w: g.w, h: g.h, data: g.data.chunks_exact(3).map(inky).collect() }
}

fn inky(p: &[u8]) -> bool {
    p[1] > 200 && p[2] > 200 && p[0] > 90
}

/// 가로줄 y 에서 가장 긴 청록 줄 (끊김 3px 까지는 이어진 것으로)
fn run(g: &Rgb, y: usize) -> Option<(usize, usize)> {
    let (mut best, mut cur): (Option<(usize, usize)>, Option<(usize, usize)>) = (None, None);
    for x in 0..g.w {
        if !teal(g.px(x, y)) {
            continue;
        }
        cur = match cur {
            Some((s, e)) if x - e <= 4 => Some((s, x)),
            _ => Some((x, x)),
        };
        if cur.map(|c| c.1 - c.0) > best.map(|c| c.1 - c.0) {
            best = cur;
        }
    }
    best.filter(|(s, e)| e - s + 1 >= ROW_MIN_W)
}

/// 고른 줄 찾기
pub fn find_row(g: &Rgb) -> Option<Row> {
    let h = ROW_H as usize;
    let mut y = 0;
    while y + h <= g.h {
        if let (Some(a), Some(b), Some(c)) = (run(g, y), run(g, y + 1), run(g, y + h - 2)) {
            let near = |p: (usize, usize), q: (usize, usize)| p.0.abs_diff(q.0) <= 6 && p.1.abs_diff(q.1) <= 12;
            if near(a, b) && near(a, c) && (y + h + 1 >= g.h || run(g, y + h + 1).is_none()) {
                return Some(Row { x0: b.0.max(c.0) as i64, x1: b.1.min(c.1) as i64, y: y as i64 });
            }
        }
        y += 1;
    }
    None
}

fn cat_text(c: &str) -> String {
    c.replace('-', "·")
}

/// 표의 이름 → 게임에 적힐 수 있는 이름들 ('수태고지(다빈치 작)' → 그대로, '수태고지', '다빈치 작')
fn spellings(name: &str) -> Vec<String> {
    let mut v = vec![name.to_string()];
    let mut rest = name;
    while let Some(i) = rest.rfind('(') {
        if let Some(s) = rest[i + 1..].strip_suffix(')') {
            if s.contains('３') || s == "바벨탑（소）" {
                v.push(s.to_string()); // 전각 글자로 적힌 다른 표기
            }
        }
        rest = rest[..i].trim_end();
        v.push(rest.to_string());
    }
    // '셀레우코스 1 세의 대리석상' 은 게임에 '셀레우코스１세의 대리석상' (전각 숫자, 빈칸 없음) 으로 적혀 있다 (2026-12-23 기록)
    for s in v.clone() {
        let mut o = String::new();
        for c in s.chars() {
            if c.is_ascii_digit() {
                o.truncate(o.trim_end().len());
                o.push(char::from_u32(c as u32 + 0xFEE0).unwrap());
            } else if !(c == ' ' && o.ends_with(|p| ('０'..='９').contains(&p))) {
                o.push(c);
            }
        }
        if o != s {
            v.push(o);
        }
    }
    // 가운뎃점은 게임의 글자와 띄어쓰기가 도감과 다를 수 있다 ('교베크리 · 테페의 석주군'. 2026-12-24 제보)
    for s in v.clone() {
        if let Some((a, b)) = s.split_once('·') {
            for d in ["·", " · ", "· ", " ·", "ㆍ", " ㆍ ", "ㆍ ", " ㆍ", "・", " ・ ", "・ ", " ・", "-", " - ", " ", ""] {
                let o = format!("{}{d}{}", a.trim_end(), b.trim_start());
                if !v.contains(&o) {
                    v.push(o);
                }
            }
        }
    }
    v
}

/// 게임 글꼴(굴림체 14px)로 그린 틀. e = 한글을 더 띄우는 폭
fn tpl(f: &mut Gulim, t: &str, e: i32) -> Option<Gray> {
    // 세 가운뎃점은 모양이 같다. 점이 한글만큼(·), 빈칸만큼(ㆍ), 하나도(・) 안 벌어지는 PC를 나눠 맡긴다
    f.render_by(t, |c| match c {
        'ㆍ' => e / 2,
        '・' => 0,
        c if c.is_ascii() => e / 2,
        _ => e,
    })
}

/// 번호·분류·이름 표. 스캐너 exe 는 크기를 줄이려고 눌러 담은 것을 푼다 (mohum-scan/build.rs)
#[allow(unexpected_cfgs)]
fn table() -> &'static str {
    #[cfg(packed)]
    return crate::pack::disc();
    #[cfg(not(packed))]
    include_str!("disc.tsv")
}

impl Reader {
    pub fn new() -> Self {
        let (mut cat, mut title, mut ids) = (HashMap::new(), HashMap::new(), HashMap::<String, BTreeSet<u32>>::new());
        for l in table().lines() {
            let mut f = l.trim_end_matches('\r').split('\t');
            let (Some(Ok(id)), Some(c), Some(n)) = (f.next().map(str::parse::<u32>), f.next(), f.next()) else { continue };
            cat.insert(id, c);
            title.insert(id, n);
            for s in spellings(n) {
                ids.entry(s).or_default().insert(id);
            }
        }
        let names: Vec<&String> = ids.keys().collect();
        let cats: Vec<String> = cat.values().copied().collect::<BTreeSet<_>>().into_iter().flat_map(|c| BTreeSet::from([c.to_string(), cat_text(c), c.replace("-마을", "-도시"), cat_text(c).replace("·마을", "·도시")])).collect();
        let mut font = Gulim::che(14).expect("굴림 글꼴을 만들 수 없음");
        let sets = SPACINGS
            .iter()
            .map(|&e| {
                let mut nm = NameMatcher::new::<String>(&[]);
                nm.extra = e;
                nm.set_names(&names);
                let l = nm.names.clone();
                nm.tpl = l.iter().map(|n| tpl(&mut font, n, e)).collect();
                nm.wide = vec![None; l.len()];
                let mut cm = NameMatcher::new::<String>(&[]);
                cm.extra = e;
                cm.set_names(&cats);
                let l = cm.names.clone();
                cm.tpl = l.iter().map(|n| tpl(&mut font, n, e)).collect();
                cm.wide = vec![None; l.len()];
                let words = WORDS.iter().map(|(id, w)| (*id, w.iter().filter_map(|t| tpl(&mut font, t, e)).map(|g| g.gt(100.0)).collect())).collect();
                let banner = [(Banner::List, "발견물의 리스트입니다."), (Banner::Cats, "보고 싶은 발견물의 분류를 선택해 주십시오.")]
                    .into_iter()
                    .filter_map(|(b, t)| tpl(&mut font, t, e).map(|g| (b, g)))
                    .collect();
                let unrep = tpl(&mut font, "미보고수", e).and_then(|g| trim_mask(&g.gt(100.0))).unwrap();
                Set { names: nm, cats: cm, words, banner, unrep }
            })
            .collect();
        let digits = ('0'..='9').filter_map(|c| tpl(&mut font, &c.to_string(), 0).and_then(|g| trim_mask(&g.gt(100.0)))).collect();
        Reader { cat, title, ids, sets, digits, spacing: None, cache: HashMap::new() }
    }

    /// HUD 에 띄울 이름 ('홍관조(북미)(북미 대륙 남동쪽 연안)' 은 게임처럼 '홍관조(북미)')
    pub fn name_of(&self, id: u32) -> &str {
        self.title.get(&id).map_or("", |s| s.find(")(").map_or(*s, |i| &s[..=i]))
    }

    pub fn len(&self) -> usize {
        self.cat.len()
    }

    fn order(&self) -> Vec<usize> {
        self.spacing.map_or_else(|| (0..SPACINGS.len()).collect(), |i| vec![i])
    }

    /// 화면 맨 위 안내글 (게임 화면 안쪽 그림에서). 밝은 바탕에 검은 글자
    pub fn banner(&self, g: &Rgb) -> Option<Banner> {
        let c = g.crop(138, 10, 460, 32);
        let dark = c.to_gray_cv().lt(90.0);
        let t = trim_mask(&dark)?;
        // 배경 무늬가 섞이지 않게 글자 폭만큼만 맞춰 본다
        let mut best = (0.0, None);
        for s in self.order().into_iter().map(|i| &self.sets[i]) {
            for (b, tpl) in &s.banner {
                if t.w + 3 < tpl.w {
                    continue;
                }
                let v = ncc(&t.crop(0, 0, tpl.w as i64, t.h as i64).to_gray(), tpl);
                if v > best.0 {
                    best = (v, Some(*b));
                }
            }
        }
        best.1.filter(|_| best.0 > 0.6)
    }

    /// 분류 창 맨 아래 망원경 그림 오른쪽의 전체 발견 수 (카드 그림 옆 숫자가 아니다, 2026-12-23 사용자).
    /// 창 자리는 '미보고수' 글자로 찾는다
    #[cfg(test)]
    pub fn total(&self, g: &Rgb) -> Option<u32> {
        let (x, y) = self.unrep(g)?;
        self.number(g, x + TOTAL_DX, y + TOTAL_DY)
    }

    /// 분류 창의 '미보고수' 글자가 있는 자리
    pub fn unrep(&self, g: &Rgb) -> Option<(i64, i64)> {
        let m = g.min_channel().gt(165.0);
        self.order().into_iter().find_map(|i| find_in(&m, &self.sets[i].unrep)).map(|(x, y)| (x as i64, y as i64))
    }

    /// 분류 창 읽기. at = '미보고수' 글자의 자리. 글자가 거기 없으면 None
    pub fn cats(&self, g: &Rgb, at: (i64, i64)) -> Option<View> {
        self.unrep(&g.crop(at.0 - 2, at.1 - 2, at.0 + 70, at.1 + 18))?;
        let mut v = View { total: self.number(g, at.0 + TOTAL_DX, at.1 + TOTAL_DY), ..Default::default() };
        for k in 0..cats::ROWS {
            let y = at.1 + cats::TOP + k as i64 * cats::ROW;
            let x = (at.0 + cats::X.0 + 90, at.0 + cats::X.1 - 6);
            if x.0 < 0 || y < 0 || y + cats::ROW > g.h as i64 {
                continue;
            }
            if (x.0..x.1).filter(|x| teal(g.px(*x as usize, (y + cats::ROW - 5) as usize))).count() as i64 * 10 > (x.1 - x.0) * 7 {
                v.pick = Some(k);
            }
            let mut best = (0.9, None);
            self.cat_row(g, (at.0 - 302, y + 6, at.0 - 208, y + 26), &mut best);
            v.rows[k] = best.1.map(|c| (c, self.number(g, at.0 - 143, y + 28)));
        }
        Some(v)
    }

    /// '미보고수' 글자가 안 보여도 분류 이름이 한 줄이라도 그 자리에 있으면 분류 화면이 가려진 것뿐이다
    pub fn cats_left(&self, g: &Rgb, at: (i64, i64)) -> bool {
        (0..cats::ROWS).any(|k| {
            let y = at.1 + cats::TOP + k as i64 * cats::ROW;
            let mut best = (0.9, None);
            self.cat_row(g, (at.0 - 302, y + 6, at.0 - 208, y + 26), &mut best);
            best.1.is_some()
        })
    }

    /// (x, y) 부터 42×18 칸의 숫자
    fn number(&self, g: &Rgb, x: i64, y: i64) -> Option<u32> {
        if x < 0 || y < 0 || y + 18 > g.h as i64 {
            return None;
        }
        let n = g.crop(x, y, x + 42, y + 18).min_channel().gt(165.0);
        let ink = |c: usize| (0..n.h).any(|r| n.data[r * n.w + c]);
        let (mut v, mut c, mut len) = (0u32, 0, 0);
        while c < n.w {
            if !ink(c) {
                c += 1;
                continue;
            }
            let s = c;
            while c < n.w && ink(c) {
                c += 1;
            }
            let d = trim_mask(&n.crop(s as i64, 0, c as i64, n.h as i64))?;
            // 한 점이라도 다르면 읽지 않는다: 틀린 수로 '다 등록했다'고 알리지 않게
            v = v * 10 + self.digits.iter().position(|t| t.w == d.w && t.h == d.h && t.data == d.data)? as u32;
            len += 1;
        }
        (1..=4).contains(&len).then_some(v)
    }

    /// 고른 줄의 이름 → (이름, 점수)
    fn name(&mut self, g: &Rgb, r: Row) -> Option<(String, f64, i64)> {
        let x = r.x0 + TEXT_DX;
        let b = ink(&g.crop(x, r.y + 1, r.x1 - 2, r.y + ROW_H - 1));
        let (bx, _, _, _) = b.bbox()?;
        let m = trim_mask(&b)?;
        let left = x + bx as i64;
        let mut key = (m.w as u16).to_le_bytes().to_vec();
        key.extend(m.packbits());
        if let Some((n, s)) = self.cache.get(&key) {
            return Some((n.clone(), *s, left));
        }
        let gm = m.to_gray();
        let mut best = (String::new(), 0.0);
        for i in self.order() {
            if let (Some(n), s, _) = self.sets[i].names.best(&gm) {
                if s > best.1 {
                    best = (n, s);
                    if s > 0.98 && m.w > 40 {
                        self.spacing = Some(i);
                    }
                }
            }
        }
        if best.1 < NAME_OK && m.w > CLIP_W {
            if let Some(b) = self.clipped(&m) {
                best = b;
            }
        }
        if self.cache.len() > 6000 {
            self.cache.clear();
        }
        self.cache.insert(key, best.clone());
        Some((best.0, best.1, left))
    }

    /// 칸보다 길어서 끝이 잘린 이름: 잘린 끝(글자 조각이나 말줄임표)을 빼고 앞부분만 견준다.
    /// 앞부분이 같은 이름이 둘 이상이면 정하지 않는다 (2026-12-24 커뮤니티 제보)
    fn clipped(&self, m: &Mask) -> Option<(String, f64)> {
        for cut in [18, 40] {
            let w = (m.w - cut) as i64;
            let a = trim_mask(&m.crop(0, 0, w, m.h as i64))?;
            let mut hit: Vec<(String, f64)> = vec![];
            for i in self.order() {
                let s = &self.sets[i].names;
                for (n, t) in s.names.iter().zip(&s.tpl) {
                    let Some(t) = t.as_ref().filter(|t| t.w > m.w) else { continue };
                    let Some(b) = trim_mask(&t.gt(100.0).crop(0, 0, w, t.h as i64)) else { continue };
                    if a.h != b.h || a.w.abs_diff(b.w) > 1 {
                        continue;
                    }
                    let v = ncc(&a.to_gray(), &b.to_gray());
                    if v >= NAME_OK {
                        hit.push((n.clone(), v));
                    }
                }
            }
            if let Some((n, v)) = hit.first() {
                return hit.iter().all(|h| self.ids[&h.0] == self.ids[n]).then(|| (n.clone(), *v));
            }
        }
        None
    }

    /// 제목(분류 이름)과 그 가운데 높이. 고른 줄이 몇 번째인지 몰라서 열 군데를 본다
    fn title(&self, g: &Rgb, r: Row, left: i64) -> Option<(&'static str, i64)> {
        let mut best: (f64, Option<(&'static str, i64)>) = (0.85, None);
        for k in 0..ROWS {
            let cy = r.y + 9 - TITLE_DY - k * ROW_H;
            if cy < 9 {
                break;
            }
            self.title_row(g, left, cy, &mut best);
        }
        best.1
    }

    fn title_row(&self, g: &Rgb, left: i64, cy: i64, best: &mut (f64, Option<(&'static str, i64)>)) {
        let mut b = (best.0, None);
        self.cat_row(g, (left, cy - 9, left + 110, cy + 9), &mut b);
        if b.0 > best.0 {
            *best = (b.0, b.1.map(|c| (c, cy)));
        }
    }

    /// 칸에 적힌 분류 이름. best 보다 비슷할 때만 바꾼다
    fn cat_row(&self, g: &Rgb, r: (i64, i64, i64, i64), best: &mut (f64, Option<&'static str>)) {
        let Some(m) = trim_mask(&g.crop(r.0, r.1, r.2, r.3).min_channel().gt(165.0)) else { return };
        if m.h < 8 || m.w < 18 {
            return;
        }
        for i in self.order() {
            if let (Some(n), s, _) = self.sets[i].cats.best(&m.to_gray()) {
                if s > best.0 {
                    let c = self.cat.values().copied().find(|c| cat_text(c).replace("·마을", "·도시") == cat_text(&n).replace("·마을", "·도시"));
                    *best = (s, c);
                }
            }
        }
    }

    /// 고른 줄 없이 제목 읽기: 제목의 가운데 높이 cy 를 알 때
    pub fn title_at(&self, g: &Rgb, r: Row, cy: i64) -> Option<(&'static str, i64)> {
        let mut best = (0.85, None);
        self.title_row(g, r.x0 + TEXT_DX + 4, cy, &mut best);
        best.1
    }

    /// 이름과 분류가 같아서 설명문을 봐야 가릴 수 있는 발견물들
    pub fn same(&self, name: &str, cat: &str) -> Vec<u32> {
        self.ids.get(name).map_or(vec![], |l| l.iter().copied().filter(|i| self.cat[i] == cat).collect())
    }

    /// 이름이 같은 짝이 있는 발견물이면 게임에 적히는 그 이름
    pub fn twin(&self, id: u32) -> Option<&str> {
        WORDS.iter().any(|w| w.0 == id).then(|| self.ids.iter().filter(|n| n.1.contains(&id) && n.1.len() > 1).map(|n| n.0.as_str()).min())?
    }

    /// 화면에 보이는 나머지 줄 (고르지 않은 줄). 목록에는 발견한 것만 나오므로 모두 발견한 것이다.
    /// 이름이 같은 발견물은 설명문이 있어야 해서 고른 줄에서만 정한다 → (결과, 줄)
    pub fn others(&mut self, g: &Rgb, r: Row, title: (&'static str, i64)) -> Vec<(Pick, Row)> {
        let mut out = vec![];
        for k in 0..ROWS {
            let q = Row { y: title.1 + TITLE_DY - 9 + k * ROW_H, ..r };
            if q.y == r.y || q.y < 0 || q.y + ROW_H > g.h as i64 {
                continue;
            }
            let Some((name, score, _)) = self.name(g, q) else { continue };
            if score < NAME_OK {
                out.push((Pick::Unknown(name, score), q));
                continue;
            }
            let ids: Vec<u32> = self.ids[&name].iter().copied().collect();
            let same: Vec<u32> = ids.iter().copied().filter(|i| self.cat[i] == title.0).collect();
            match (same.as_slice(), ids.as_slice()) {
                ([i], _) | ([], [i]) => out.push((Pick::Id(*i), q)),
                _ => out.push((Pick::Same(name), q)),
            }
        }
        out
    }

    /// 설명문에 낱말이 몇 개 있는지
    fn hits(&self, desc: &Mask, id: u32) -> usize {
        self.order().into_iter().map(|i| self.sets[i].words.get(&id).map_or(0, |w| w.iter().filter(|t| has(desc, t)).count())).max().unwrap_or(0)
    }

    /// 고른 줄이 어느 발견물인지 → (결과, 게임 분류와 제목 높이)
    pub fn read(&mut self, g: &Rgb, r: Row) -> Option<(Pick, Option<(&'static str, i64)>)> {
        let (name, score, left) = self.name(g, r)?;
        let title = self.title(g, r, left);
        let cat = title.map(|t| t.0);
        if score < NAME_OK {
            return Some((Pick::Unknown(name, score), title));
        }
        let all: Vec<u32> = self.ids[&name].iter().copied().collect();
        let mut ids: Vec<u32> = all.iter().copied().filter(|i| cat.is_none_or(|c| self.cat[i] == c)).collect();
        if ids.is_empty() {
            ids = all; // 게임과 도감의 분류가 다른 발견물
        }
        if ids.len() > 1 {
            if let Some((_, cy)) = title {
                let desc = g.crop(left + DESC_DX, cy + 26, left + DESC_DX + 172, cy + 252).min_channel().gt(165.0);
                let mut h: Vec<(usize, u32)> = ids.iter().map(|&i| (self.hits(&desc, i), i)).collect();
                h.sort_by(|a, b| b.cmp(a));
                if h[0].0 > h[1].0 {
                    ids = vec![h[0].1];
                }
            }
        }
        Some((if ids.len() == 1 { Pick::Id(ids[0]) } else { Pick::Same(name) }, title))
    }
}

/// 글자 그림 안에 낱말 그림이 있나 (굴림 비트맵이라 거의 똑같이 겹친다)
fn has(img: &Mask, t: &Mask) -> bool {
    find_in(img, t).is_some()
}

/// 낱말 그림이 있는 자리 (왼쪽, 위)
fn find_in(img: &Mask, t: &Mask) -> Option<(usize, usize)> {
    if t.w > img.w || t.h > img.h {
        return None;
    }
    let on: Vec<(usize, usize)> = (0..t.h).flat_map(|y| (0..t.w).map(move |x| (x, y))).filter(|(x, y)| t.data[y * t.w + x]).collect();
    let miss_max = on.len() / 25;
    let off_max = (t.w * t.h - on.len()) / 20;
    (0..=img.h - t.h).find_map(|y0| {
        (0..=img.w - t.w).find(|&x0| {
            let mut miss = 0;
            for (x, y) in &on {
                if !img.data[(y0 + y) * img.w + x0 + x] {
                    miss += 1;
                    if miss > miss_max {
                        return false;
                    }
                }
            }
            let total = (0..t.h).map(|y| img.data[(y0 + y) * img.w + x0..][..t.w].iter().filter(|v| **v).count()).sum::<usize>();
            total <= on.len() + off_max
        }).map(|x0| (x0, y0))
    })
}

/// 이 줄에 이름 같은 글자가 적혔나 (무슨 이름인지는 모른다). 비친 배경은 시작 자리·높이·빽빽함·사이 틈 가운데 하나는 글자와 다르다
pub fn texty(g: &Rgb, r: Row) -> bool {
    let b = ink(&g.crop(r.x0 + TEXT_DX, r.y + 1, r.x1 - 2, r.y + ROW_H - 1));
    let Some((x, y, _, _)) = b.bbox() else { return false };
    let Some(m) = trim_mask(&b) else { return false };
    let n = m.data.iter().filter(|v| **v).count() as f64 / (m.w * m.h) as f64;
    let (mut gap, mut most) = (0, 0);
    for x in 0..m.w {
        gap = if (0..m.h).any(|y| m.data[y * m.w + x]) { 0 } else { gap + 1 };
        most = most.max(gap);
    }
    (1..=10).contains(&x) && (1..=5).contains(&y) && (8..=14).contains(&m.h) && m.w >= 12 && most <= 20 && (0.1..0.55).contains(&n)
}

/// 그 줄의 글자 모양
pub fn shape(g: &Rgb, r: Row) -> Vec<u8> {
    ink(&g.crop(r.x0 + TEXT_DX, r.y + 1, r.x1 - 2, r.y + ROW_H - 1)).packbits()
}

/// 화면이 바뀌었는지 볼 열쇠: 고른 줄의 자리·글자와 설명문 글자 (배경이 비쳐 흔들리는 것은 뺀다)
pub fn key(g: &Rgb, r: Row) -> Vec<u8> {
    let mut k = (r.y as i32).to_le_bytes().to_vec();
    k.extend(ink(&g.crop(r.x0 + TEXT_DX, r.y + 1, r.x1 - 2, r.y + ROW_H - 1)).packbits());
    let x = r.x0 + TEXT_DX + 4 + DESC_DX;
    k.extend(g.crop(x, 41, x + 172, g.h as i64).min_channel().gt(165.0).packbits());
    k
}

/// 클릭할 줄에 두른 빨간 네모는 화면 복사에도 찍힌다. 네모는 글자가 없는 점에만 그리므로, 거기를 그 줄의 바탕색으로 되돌린다.
/// 글자는 줄의 2~14번째 점에 있지만 3~15번째에 그려지는 창도 있다 (2026-12-28 사용자의 캡처). 글자색인 점은 어디에 있든 지우지 않는다
pub fn unframe(g: &mut Rgb, x: (i64, i64), cy: i64) {
    let top = cy + TITLE_DY - 9;
    let (x0, x1) = (x.0.max(0), x.1.min(g.w as i64 - 1));
    let red = |g: &Rgb, y: i64| {
        y >= 0 && y < g.h as i64 && (x0..=x1).filter(|x| { let p = g.px(*x as usize, y as usize).map(|v| v as i32); p[0] > 140 && p[0] > p[1] + 60 && p[0] > p[2] + 60 }).count() as i64 * 10 > (x1 - x0) * 6
    };
    if !(0..ROWS).any(|k| red(g, top + k * ROW_H - 1) || red(g, top + k * ROW_H)) {
        return;
    }
    for y0 in (0..ROWS).map(|k| top + k * ROW_H).filter(|y| *y >= 0 && y + ROW_H <= g.h as i64) {
        let c = g.px((x0 + 16) as usize, (y0 + 8) as usize);
        for y in y0..y0 + ROW_H {
            for x in (x0..=x1).filter(|x| !(2..16).contains(&(y - y0)) || *x < x0 + 3 || *x > x1 - 3) {
                let i = (y as usize * g.w + x as usize) * 3;
                if !inky(&g.data[i..i + 3]) {
                    g.data[i..i + 3].copy_from_slice(&c);
                }
            }
        }
    }
}

/// 목록 제목의 글자. 고른 줄이 없을 때 목록이 아직 열려 있는지 견줘 본다
pub fn bar(g: &Rgb, x0: i64, cy: i64) -> Mask {
    g.crop(x0 + TEXT_DX, cy - 9, x0 + TEXT_DX + 114, cy + 9).min_channel().gt(165.0)
}

/// 두 제목이 같은가 (배경이 조금 비치는 것은 봐준다)
pub fn same_bar(a: &Mask, b: &Mask) -> bool {
    let on = a.data.iter().filter(|v| **v).count();
    let off = a.data.iter().zip(&b.data).filter(|(p, q)| p != q).count();
    a.data.len() == b.data.len() && on > 20 && off * 4 <= on
}

/// 고른 줄이 없을 때의 열쇠: 보이는 열 줄의 글자
pub fn sheet_key(g: &Rgb, r: Row, cy: i64) -> Vec<u8> {
    let y = cy + TITLE_DY - 9;
    ink(&g.crop(r.x0 + TEXT_DX, y, r.x1 - 2, y + ROWS * ROW_H)).packbits()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(f: &str) -> Rgb {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(f);
        recog::pngio::load_rgb(&std::fs::read(p).unwrap()).unwrap()
    }

    /// 사용자 캡처 3장: 창 크기 둘, 글자 간격 둘
    #[test]
    fn reads_captures() {
        let mut r = Reader::new();
        assert_eq!(r.len(), 3910);
        for (f, name, cat) in [("list_a.png", "크노소스 궁전", "사적"), ("list_b.png", "로스킬레 대성당", "종교건축물"), ("list_c.png", "게벨 바르칼", "사적"), ("list_d.png", "람세스 2세의 머리장식", "역사유물"), ("list_e.png", "홍관조(중남미)", "조류")] {
            r.spacing = None;
            let g = load(f);
            let row = find_row(&g).expect(f);
            let (p, c) = r.read(&g, row).map(|(p, t)| (p, t.map(|t| t.0))).unwrap();
            let want = *r.ids[name].iter().next().unwrap();
            assert_eq!((p, c), (Pick::Id(want), Some(cat)), "{f} {row:?}");
        }
    }

    /// 글자가 한 점 아래(줄의 3~15번째 점)에 그려지는 창: 네모를 지울 때 글자 맨 아랫줄까지 지워 열 줄을 다 못 읽었다 (2026-12-28 사용자의 캡처)
    #[test]
    fn reads_under_red_boxes() {
        let mut g = load("list_f.png");
        let mut rd = Reader::new();
        let cy = 25;
        unframe(&mut g, (14, 291), cy);
        let r = find_row(&g).expect("고른 줄을 못 찾음");
        assert_eq!(r, Row { x0: 14, x1: 291, y: 77 });
        let (p, t) = rd.read(&g, r).unwrap();
        assert_eq!((p, t), (Pick::Id(2737), Some(("미술품", cy))));
        let l: Vec<Pick> = rd.others(&g, r, ("미술품", cy)).into_iter().map(|p| p.0).collect();
        let same = || Pick::Same("라오콘".into());
        assert_eq!(l, [Pick::Id(1304), Pick::Id(1260), Pick::Id(2487), Pick::Id(1305), Pick::Id(1261), Pick::Id(2902), Pick::Id(1262), same(), same()]);
    }

    #[test]
    fn reads_banner() {
        let r = Reader::new();
        for f in ["top_a.png", "top_b.png"] {
            assert_eq!(r.banner(&load(f)), Some(Banner::List), "{f}");
        }
        assert_eq!(r.banner(&load("list_a.png")), None);
    }

    /// 분류 화면: 망원경 옆 숫자만 읽는다. 게임 화면 어디에 있어도 찾고, 목록 화면에서는 읽지 않는다
    #[test]
    fn reads_total() {
        let r = Reader::new();
        let g = load("cats.png");
        let m = g.min_channel().gt(165.0);
        println!("미보고수 자리 {:?}", find_in(&m, &r.sets[0].unrep));
        assert_eq!(r.total(&g), Some(1231));
        // 세 자리, 미보고 1개, 아래로 내린 목록
        assert_eq!(r.total(&load("cats_b.png")), Some(168));
        // 1680×1050 화면 한가운데에 얹기
        let mut c = Rgb::new(1680, 1050, vec![90; 1680 * 1050 * 3]);
        for y in 0..g.h {
            let i = ((y + 300) * c.w + 555) * 3;
            c.data[i..i + g.w * 3].copy_from_slice(&g.data[y * g.w * 3..][..g.w * 3]);
        }
        let t = std::time::Instant::now();
        assert_eq!(r.total(&c), Some(1231));
        println!("전체 화면에서 {:.1}ms", t.elapsed().as_secs_f64() * 1000.0);
        // 다른 숫자: 망원경 옆을 지우고 새로 그린다 (모든 숫자, 1~4자리, 오른쪽·왼쪽 맞춤)
        let mut f = Gulim::che(14).unwrap();
        let (x, y) = find_in(&m, &r.sets[0].unrep).unwrap();
        let (x, y) = ((x as i64 + TOTAL_DX) as usize, (y as i64 + TOTAL_DY) as usize);
        for v in [5u32, 24, 161, 780, 1069, 2345, 3910] {
            let s = f.render(&v.to_string(), 0, 0).unwrap();
            for at in [8, 36 - s.w] {
                let mut k = g.clone();
                for yy in 0..18 {
                    let i = ((y + yy) * k.w + x) * 3;
                    k.data[i..i + 42 * 3].fill(20);
                }
                for yy in 0..s.h {
                    for xx in 0..s.w {
                        if s.at(xx, yy) > 100.0 {
                            let i = ((y + 3 + yy) * k.w + x + at + xx) * 3;
                            k.data[i..i + 3].fill(255);
                        }
                    }
                }
                assert_eq!(r.total(&k), Some(v));
            }
        }
        for f in ["list_a.png", "list_b.png", "list_d.png", "top_a.png"] {
            assert_eq!(r.total(&load(f)), None, "{f}");
        }
    }

    /// 고르지 않은 줄도 같은 방법으로 맞는다 (청록을 뺀 글자 모양은 같다): 세 장에 보이는 이름 전부
    #[test]
    fn reads_every_visible_name() {
        let mut r = Reader::new();
        let want: [(&str, &[&str]); 3] = [
            ("list_a.png", &["크노소스 궁전", "카파도키아", "보인계곡 유적군", "파포스", "카르타고 유적", "올림피아 유적", "카르낙 거석군"]),
            ("list_b.png", &["로스킬레 대성당", "파간유적", "아부심벨 신전", "노틀담 대성당", "브리하티슈바라 사원", "현공사", "룩소르 카르낙 신전", "주간티아", "악숨 석주군", "양 머리의 스핑크스"]),
            ("list_c.png", &["게벨 바르칼", "누라게", "벨렝가 요새", "비블로스", "아피아의 가도", "올림피아 유적", "치첸이트사", "카르타고 유적", "카파도키아", "쿠스코"]),
        ];
        let mut bad = vec![];
        for (f, names) in want {
            r.spacing = None;
            let g = load(f);
            let row = find_row(&g).unwrap();
            for (k, n) in names.iter().enumerate() {
                let got = r.name(&g, Row { y: row.y + k as i64 * ROW_H, ..row }).unwrap();
                println!("{f} {k} {} {:.3}", got.0, got.1);
                if got.0 != *n || got.1 < 0.99 {
                    bad.push(format!("{f} {k} {n} → {} {:.3}", got.0, got.1));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }

    /// 이름이 같은 발견물: 설명문 칸에 낱말을 그려 넣어 가려지는지
    #[test]
    fn tells_same_names_apart() {
        let mut r = Reader::new();
        for e in 0..SPACINGS.len() {
            r.spacing = Some(e);
            for (id, w) in WORDS {
                let mut img = Mask { w: 172, h: 226, data: vec![false; 172 * 226] };
                let t = tpl(&mut Gulim::che(14).unwrap(), w[0], SPACINGS[e]).unwrap().gt(100.0);
                for y in 0..t.h {
                    for x in 0..t.w {
                        img.data[(y + 40) * 172 + x + 9] = t.data[y * t.w + x];
                    }
                }
                assert!(r.hits(&img, *id) >= 1, "{id}");
            }
        }
        // 낱말이 없는 '같은 이름'은 분류로 갈리는 것뿐이어야 한다
        let known: BTreeSet<u32> = WORDS.iter().map(|w| w.0).collect();
        for (n, ids) in &r.ids {
            for a in ids {
                for b in ids {
                    assert!(a == b || r.cat[a] != r.cat[b] || (known.contains(a) && known.contains(b)), "{n}: {a} {b}");
                }
            }
        }
    }
    /// 2026-12-23 사용자 기록에서 못 읽은 이름 8개를 게임 표기대로 그려서 읽는다 (굴림으로 비교하면 0.70~0.94 로 떨어졌다)
    #[test]
    fn reads_digits_and_brackets() {
        let mut f = Gulim::che(14).unwrap();
        let r = Reader::new();
        for (v, id) in [("오토1세의 왕관", 1495), ("프톨레마이오스1세의 왕홀", 1119), ("람세스 2세의 머리장식", 1095), ("셀레우코스１세의 대리석상", 1042), ("긴꼬리제비나비(수컷)", 3260), ("긴꼬리제비나비(암컷)", 3261), ("홍관조(북미)", 3486), ("홍관조(중남미)", 2129)] {
            for (k, e) in SPACINGS.iter().enumerate() {
                let g = tpl(&mut f, v, *e).unwrap().gt(100.0).to_gray();
                let (n, s, _) = r.sets[k].names.best(&g);
                let n = n.unwrap();
                assert!(s > 0.99 && r.ids[&n].iter().eq([id].iter()), "{v} 간격 {e} → {n} {s:.3} {:?}", r.ids[&n]);
            }
        }
    }

    /// 칸보다 긴 이름은 게임이 끝을 잘라 그린다 (2026-12-24 커뮤니티: '마르쿠스 아우렐리우스 황제의 기마상').
    /// 글자째 잘리든, 글자 중간에서 잘리든, 말줄임표가 붙든 읽어야 한다
    #[test]
    fn reads_clipped_names() {
        let mut f = Gulim::che(14).unwrap();
        let (mut n, mut bad) = (0, vec![]);
        for (k, e) in SPACINGS.iter().enumerate() {
            let mut r = Reader::new();
            let l: Vec<(String, BTreeSet<u32>)> = r.ids.iter().map(|(n, i)| (n.clone(), i.clone())).collect();
            for (name, ids) in l {
                let full = tpl(&mut f, &name, *e).unwrap().gt(100.0);
                if full.w <= 254 {
                    continue;
                }
                n += 1;
                let mut part = name.clone();
                while tpl(&mut f, &part, *e).unwrap().w > 254 {
                    part.pop();
                }
                let mut dots = part.clone();
                while tpl(&mut f, &format!("{dots}..."), *e).unwrap().w > 254 {
                    dots.pop();
                }
                let whole = tpl(&mut f, &part, *e).unwrap().gt(100.0);
                let dots = tpl(&mut f, &format!("{dots}..."), *e).unwrap().gt(100.0);
                for (how, m) in [("글자 중간", full.crop(0, 0, 254, full.h as i64)), ("글자째", whole), ("말줄임표", dots)] {
                    // 고른 줄처럼 그린다
                    let mut g = Rgb::new(290, 24, [58u8, 158, 148].repeat(290 * 24));
                    for y in 0..m.h {
                        for x in 0..m.w {
                            if m.data[y * m.w + x] {
                                let i = ((y + 5) * 290 + x + 23) * 3;
                                g.data[i..i + 3].fill(255);
                            }
                        }
                    }
                    r.spacing = Some(k);
                    let got = r.name(&g, Row { x0: 2, x1: 281, y: 2 }).unwrap();
                    println!("간격 {e} {how} {name} → {} {:.3}", got.0, got.1);
                    if got.1 < NAME_OK || r.ids[&got.0] != ids {
                        bad.push(format!("간격 {e} {how} {name} → {} {:.3}", got.0, got.1));
                    }
                }
            }
        }
        assert!(n > 0 && bad.is_empty(), "{n}개 중 {bad:#?}");
    }

    /// 가운뎃점이 든 이름은 게임이 점과 빈칸을 다르게 적어도 읽는다 (2026-12-24 제보: '교베크리 · 테페의 석주군')
    #[test]
    fn reads_middle_dots() {
        let mut f = Gulim::che(14).unwrap();
        let mut bad = vec![];
        for (k, e) in SPACINGS.iter().enumerate() {
            let mut r = Reader::new();
            r.spacing = Some(k);
            for (a, b, id) in [("교베크리", "테페의 석주군", 567), ("히에라폴리스", "파묵칼레", 556), ("카르타", "마리나", 585), ("개거", "하크라 강", 594)] {
                for d in ["·", " · ", "· ", " ·", "ㆍ", " ㆍ ", "・", " ・ ", "-", " - ", " ", ""] {
                    for dot in 0..=*e {
                        let t = format!("{a}{d}{b}");
                        let g = f.render_by(&t, |c| if "·ㆍ・".contains(c) { dot } else if c.is_ascii() { e / 2 } else { *e }).unwrap();
                        let (n, s, _) = r.sets[k].names.best(&g.gt(100.0).to_gray());
                        let n = n.unwrap();
                        if s < NAME_OK || !r.ids[&n].iter().eq([id].iter()) {
                            bad.push(format!("간격 {e} 점 {dot} '{t}' → {n} {s:.3}"));
                        }
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{} {bad:#?}", bad.len());
    }

    /// 표의 모든 이름이 자기 자신으로 읽히는지: 다른 이름과 헷갈리는 것이 없어야 한다
    #[test]
    fn every_name_is_distinct() {
        // 오래 걸려서 네 갈래로 나눠 본다
        let j: Vec<_> = (0..4)
            .map(|part| {
                std::thread::spawn(move || {
                    let r = Reader::new();
                    let s = &r.sets[0].names;
                    let mut l: Vec<_> = s.names.iter().zip(&s.tpl).collect();
                    l.sort_by_key(|x| x.0);
                    l.iter()
                        .skip(part)
                        .step_by(4)
                        .filter_map(|(n, t)| {
                            let b = s.best(&t.as_ref().unwrap().gt(100.0).to_gray()).0.unwrap();
                            (r.ids[&b] != r.ids[*n]).then(|| format!("{n} → {b}"))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let bad: Vec<String> = j.into_iter().flat_map(|j| j.join().unwrap()).collect();
        assert!(bad.is_empty(), "{} {bad:?}", bad.len());
    }
}
