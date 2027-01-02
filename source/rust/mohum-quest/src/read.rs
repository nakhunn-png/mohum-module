//! 그림 → 알선서 칸 이름, 퀘스트 창의 제목·의뢰소·고른 번호. 글자는 발견물 목록과 같은 굴림체 14px
use recog::Rgb;
use recog::cv::{Gray, Mask, trim_mask};
use recog::font::Gulim;
use recog::names::NameMatcher;
use std::collections::{BTreeSet, HashMap};

pub const BOXES: [&str; 20] = [
    "대서양", "카리브 해", "중남미 동해안", "중남미 서해안", "북미 동해안", "북미 서해안", "유럽 서부", "유럽 동부", "유럽 북부", "러시아",
    "북아프리카", "서아프리카", "동아프리카", "터키·근동", "아랍", "페르시아", "인도", "동아시아", "동남아시아", "오세아니아",
];
/// PC에 따라 한글이 2px 더 벌어진다 (스캐너와 같음)
const SPACINGS: [i32; 2] = [0, 2];
const OK: f64 = 0.97;

pub struct Quest {
    pub id: &'static str,
    pub name: &'static str,
    pub at: Vec<&'static str>,
    pub calc: &'static str,
    pub to: &'static str,
    /// 모험웹 상세 창의 「선행」·「후행」 줄이 있나
    pub pre: bool,
    pub post: bool,
    /// 발견물이 있나 (모험웹의 「발견물 없음」과 같은 기준)
    pub disc: bool,
}

/// 고른 퀘스트의 선행·후행, 발견물과 도착지. 이름이 같은 퀘스트끼리 서로 다르면 None
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Info {
    pub pre: Option<bool>,
    pub post: Option<bool>,
    pub disc: Option<bool>,
    pub to: Option<&'static str>,
}

struct Set {
    e: i32,
    /// 확인 창의 '소비하여'
    spend: Mask,
    /// 퀘스트 창의 은색 이름표 '퀘스트 의뢰소' (둘레 1점 포함)
    label: Mask,
    /// 퀘스트를 받는 창의 왼쪽 위 이름표 '의뢰'. 내 퀘스트창에는 없다
    list: Mask,
    /// 이미 받은 퀘스트에만 나오는 '※같은 퀘스트는 / 중복해서 받을 수 없습니다.' 의 두 조각
    taken: [Mask; 2],
    /// (칸, 둘째 줄의 글자, 첫 줄 끝에 남은 글자)
    boxes: Vec<(usize, Option<Mask>, Option<Mask>)>,
    names: NameMatcher,
    offices: NameMatcher,
}

pub struct Reader {
    pub quests: Vec<Quest>,
    ids: HashMap<String, Vec<usize>>,
    sets: Vec<Set>,
    cache: HashMap<Vec<u8>, Option<String>>,
}
unsafe impl Send for Reader {}

/// 퀘스트 창에서 읽은 것
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    /// 왼쪽 목록에서 고른 번호 (1~10)
    pub no: Option<usize>,
    /// 도감의 이름. 못 읽으면 None
    pub name: Option<String>,
    /// '마르세이유 모험가조합'
    pub office: Option<String>,
}

fn tpl(f: &mut Gulim, t: &str, e: i32) -> Option<Gray> {
    f.render_by(t, |c| match c {
        'ㆍ' => e / 2,
        '・' => 0,
        c if c.is_ascii() => e / 2,
        _ => e,
    })
}

fn white(g: &Rgb) -> Mask {
    g.min_channel().gt(200.0)
}

/// 모험웹이 이름이 같은 퀘스트를 가르려고 뒤에 붙인 괄호를 뗀 이름. 게임에는 「중급 모험가과정 수료 검정 시험」처럼 괄호 없이 나온다 (2027-01-03 사용자)
fn bare(n: &str) -> Option<String> {
    let (a, b) = n.split_once('(')?;
    b.ends_with(')').then(|| a.trim_end().replace("검정시험", "검정 시험"))
}

/// 게임에 적힐 수 있는 다른 표기
fn spellings(n: &str) -> BTreeSet<String> {
    let mut v = BTreeSet::from([n.to_string()]);
    for s in v.clone() {
        for (a, b) in [("(", " ("), (" (", "("), ("...", "…"), ("…", "..."), ("!", "！"), ("?", "？"), ("~", "～"), (",", ", "), (", ", ",")] {
            if s.contains(a) {
                v.insert(s.replace(a, b));
            }
        }
        if let Some((a, b)) = s.split_once(['·', 'ㆍ', '・']) {
            for d in ["·", " · ", "ㆍ", " ㆍ ", "・", " ・ "] {
                v.insert(format!("{}{d}{}", a.trim_end(), b.trim_start()));
            }
        }
        if s.chars().any(|c| c.is_ascii_digit()) {
            v.insert(s.chars().map(|c| if c.is_ascii_digit() { char::from_u32(c as u32 + 0xFEE0).unwrap() } else { c }).collect());
        }
    }
    v
}

/// (x0,y0) 에 놓았을 때 틀과 같은가. want(그림의 점, 틀의 점) 이 어긋난 점이 4% 를 넘으면 아니다
fn fits(img: &Mask, t: &Mask, pts: &[(usize, bool)], x0: usize, y0: usize) -> bool {
    let max = pts.len() / 25;
    let mut miss = 0;
    for (k, &(i, v)) in pts.iter().enumerate() {
        if img.data[(y0 + i / t.w) * img.w + x0 + i % t.w] != v {
            miss += 1;
            // 처음 열두 점에서 둘이 어긋나면 바로 버린다 (거의 모든 자리가 여기서 끝난다)
            if miss > max || (k < 12 && miss > 1) {
                return false;
            }
        }
    }
    true
}

fn points(t: &Mask) -> Vec<(usize, bool)> {
    // 띄엄띄엄 먼저 보아 아닌 자리를 빨리 버린다. 글자 점과 바탕 점을 번갈아 본다
    let split = |v: bool| {
        let l: Vec<usize> = (0..t.data.len()).filter(|&i| t.data[i] == v).collect();
        (0..7).flat_map(|k| l.iter().copied().skip(k).step_by(7).collect::<Vec<_>>()).collect::<Vec<_>>()
    };
    let (on, off) = (split(true), split(false));
    (0..on.len().max(off.len())).flat_map(|i| [on.get(i).map(|p| (*p, true)), off.get(i).map(|p| (*p, false))]).flatten().collect()
}

fn find(img: &Mask, t: &Mask) -> Option<(usize, usize)> {
    if t.w > img.w || t.h > img.h {
        return None;
    }
    let pts = points(t);
    (0..=img.h - t.h).find_map(|y| (0..=img.w - t.w).find(|&x| fits(img, t, &pts, x, y)).map(|x| (x, y)))
}

/// 틀 둘레에 빈 점을 한 줄 두른다
fn margin(m: &Mask) -> Mask {
    let (w, h) = (m.w + 2, m.h + 2);
    let mut data = vec![false; w * h];
    for y in 0..m.h {
        for x in 0..m.w {
            data[(y + 1) * w + x + 1] = m.data[y * m.w + x];
        }
    }
    Mask { w, h, data }
}

/// 퀘스트 표. 스캐너 exe 는 크기를 줄이려고 눌러 담은 것을 푼다 (mohum-scan/build.rs)
#[allow(unexpected_cfgs)]
fn table() -> &'static str {
    #[cfg(packed)]
    return crate::pack::quest();
    #[cfg(not(packed))]
    include_str!("quest.tsv")
}

impl Reader {
    pub fn new() -> Self {
        let mut quests = vec![];
        for l in table().lines() {
            let f: Vec<&'static str> = l.trim_end_matches('\r').split('\t').collect();
            if let [id, name, at, calc, to, link] = f[..] {
                quests.push(Quest { id, name, at: at.split(',').filter(|s| !s.is_empty()).collect(), calc, to, pre: link.contains('p'), post: link.contains('n'), disc: link.contains('v') });
            }
        }
        let mut ids: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, q) in quests.iter().enumerate() {
            for s in spellings(q.name) {
                ids.entry(s).or_default().push(i);
            }
        }
        // 괄호 없는 이름의 퀘스트가 따로 있으면 그것이 그 이름의 주인이다
        let own: BTreeSet<&str> = quests.iter().map(|q| q.name).collect();
        for (i, q) in quests.iter().enumerate() {
            for s in bare(q.name).filter(|b| !own.contains(b.as_str())).iter().flat_map(|b| spellings(b)) {
                ids.entry(s).or_default().push(i);
            }
        }
        let names: Vec<&String> = ids.keys().collect();
        let cities: BTreeSet<&str> = quests.iter().flat_map(|q| q.at.iter().copied()).collect();
        let offices: Vec<String> = cities.iter().flat_map(|c| ["모험가조합", "상인조합", "해양조합"].map(|g| format!("{c} {g}"))).collect();
        let mut f = Gulim::che(14).expect("굴림 글꼴을 만들 수 없음");
        let sets = SPACINGS
            .iter()
            .map(|&e| {
                let mut mask = |t: &str| tpl(&mut f, t, e).and_then(|g| trim_mask(&g.gt(100.0)));
                let (spend, label) = (mask("소비하여").unwrap(), margin(&mask("퀘스트 의뢰소").unwrap()));
                let list = margin(&mask("의뢰").unwrap());
                let taken = [mask("중복해서").unwrap(), mask("같은").unwrap()];
                let mut boxes = vec![];
                for (i, b) in BOXES.iter().enumerate() {
                    let forms: Vec<String> = match b.split_once('·') {
                        Some((a, c)) => ["·", " · ", "· ", " ·", "ㆍ", " ㆍ ", "ㆍ ", " ㆍ", "・", " ・ ", "・ ", " ・"].map(|d| format!("{a}{d}{c}")).to_vec(),
                        None => vec![b.to_string()],
                    };
                    for t in forms {
                        let c: Vec<char> = format!("{t} 방면 퀘스트를").chars().collect();
                        // 줄은 글자 아무 데서나 바뀐다 ('동아프 / 리카 방면'). 첫 줄에는 많아야 네 글자쯤 들어간다
                        for k in 0..=5 {
                            let (a, z): (String, String) = (c[..k].iter().collect(), c[k..].iter().collect());
                            boxes.push((i, mask(z.trim()), mask(a.trim())));
                        }
                    }
                }
                let mut nm = |l: &[String]| {
                    let mut m = NameMatcher::new::<String>(&[]);
                    m.extra = e;
                    m.set_names(l);
                    let l = m.names.clone();
                    m.tpl = l.iter().map(|n| tpl(&mut f, n, e)).collect();
                    m.wide = vec![None; l.len()];
                    m
                };
                Set { e, spend, label, list, taken, boxes, names: nm(&names.iter().map(|s| s.to_string()).collect::<Vec<_>>()), offices: nm(&offices) }
            })
            .collect();
        Reader { quests, ids, sets, cache: HashMap::new() }
    }

    /// '의뢰알선서 10장을 소비하여 ○○ 방면 퀘스트를 제시합니다' → (칸 번호, '소비하여' 의 자리)
    pub fn dialog(&self, g: &Rgb) -> Option<(usize, (i64, i64))> {
        let m = white(g);
        self.sets.iter().find_map(|s| {
            let (x, y) = find(&m, &s.spend)?;
            let (x, y) = (x as i64, y as i64);
            // 첫 줄에 남은 글자와 둘째 줄의 '…방면'. 첫 줄은 창 오른쪽 끝까지, 둘째 줄은 창 왼쪽부터 본다
            let tail = trim_mask(&m.crop(x + s.spend.w as i64 + 2, y - 3, x + s.spend.w as i64 + 62 + s.e as i64 * 3, y + 15));
            // 줄의 왼쪽 끝은 '의뢰알선서 10장을 ' 만큼 왼쪽 (한글 7, 반 칸 4)
            let left = x - (7 * (14 + s.e) + 4 * (7 + s.e / 2)) as i64;
            let next = trim_mask(&m.crop(left - 5, y + 16, left + 270, y + 34))?;
            let same = |a: &Mask, b: &Mask| a.w == b.w && a.h == b.h && a.data.iter().zip(&b.data).filter(|(p, q)| p != q).count() * 25 <= a.data.iter().filter(|v| **v).count();
            let (i, _, _) = s.boxes.iter().find(|(_, z, a)| {
                let head = match (a, &tail) {
                    (None, None) => true,
                    (Some(a), Some(t)) => same(a, t),
                    _ => false,
                };
                // 둘째 줄은 뒤에 ' 퀘스트를 …' 이 이어지므로 앞부분만 견준다
                head && z.as_ref().is_some_and(|z| z.w < next.w && trim_mask(&next.crop(0, 0, z.w as i64, next.h as i64)).is_some_and(|n| same(z, &n)))
            })?;
            Some((*i, (x, y)))
        })
    }

    /// 퀘스트를 받는 창의 '퀘스트 의뢰소' 이름표 자리. 내 퀘스트창에도 같은 이름표가 있어서, 두루마리 위의 '의뢰' 가 있을 때만 (2026-12-28 사용자)
    pub fn label(&self, g: &Rgb) -> Option<(i64, i64)> {
        // 은색 바탕에 검은 글자: 어두운 점이 글자
        let m = g.min_channel().lt(110.0);
        self.sets.iter().find_map(|s| {
            let (x, y) = find(&m, &s.label).map(|(x, y)| (x as i64 + 1, y as i64 + 1))?;
            find(&m.crop(x - 145, y - 78, x - 80, y - 45), &s.list).map(|_| (x, y))
        })
    }

    /// 이미 받은 퀘스트인가. 받은 퀘스트는 어느 칸으로 뽑아도 목록에 늘 나온다 (2026-12-28 사용자)
    /// 받은 퀘스트의 두루마리는 번호까지 어둡다. 아래의 글은 때에 따라 다르다: 받을 자리가 다 찼으면 어느 퀘스트에나 '더 이상 퀘스트를 …' 이 나온다
    pub fn taken(&self, g: &Rgb, (ax, ay): (i64, i64), no: usize) -> bool {
        let (x, y) = slot((ax, ay), no);
        // 받지 않은 것은 번호의 흰 점이 145개 이상, 받은 것은 0개
        if white(&g.crop(x + 4, y + 4, x + 46, y + 46)).data.iter().filter(|v| **v).count() < 40 {
            return true;
        }
        let m = white(&g.crop(ax + 300, ay + 150, ax + 545, ay + 290));
        self.sets.iter().any(|s| s.taken.iter().any(|t| find(&m, t).is_some()))
    }

    fn text(&mut self, m: &Mask, office: bool) -> Option<String> {
        let mut key = vec![office as u8, m.w as u8, (m.w >> 8) as u8];
        key.extend(m.packbits());
        if let Some(v) = self.cache.get(&key) {
            return v.clone();
        }
        let g = m.to_gray();
        let best = self.sets.iter().map(|s| (if office { &s.offices } else { &s.names }).best(&g)).max_by(|a, b| a.1.total_cmp(&b.1));
        // 의뢰소는 빈칸이 한 점 다르게 그려져 0.95 쯤 나온다. 후보가 적어 2등과의 차이로 확인한다
        let v = best.filter(|b| if office { b.1 >= 0.9 && b.2 >= 0.1 } else { b.1 >= OK }).and_then(|b| b.0);
        if self.cache.len() > 4000 {
            self.cache.clear();
        }
        self.cache.insert(key, v.clone());
        v
    }

    /// 이름표 자리 (ax, ay) 를 알 때 창을 읽는다
    pub fn quest(&mut self, g: &Rgb, (ax, ay): (i64, i64)) -> Seen {
        let title = title_mask(g, (ax, ay));
        let office = trim_mask(&white(&g.crop(ax - 12, ay + 19, ax + 270, ay + 37)));
        Seen { no: chosen(g, (ax, ay)), name: title.and_then(|m| self.text(&m, false)), office: office.and_then(|m| self.text(&m, true)) }
    }

    /// 이름과 받는 도시로 퀘스트를 정한다. 이름이 같은 것이 둘 이상이면 모두
    pub fn which(&self, name: &str, office: Option<&str>) -> Vec<&Quest> {
        let all: Vec<&Quest> = self.ids.get(name).into_iter().flatten().map(|&i| &self.quests[i]).collect();
        let city = office.and_then(|o| o.rsplit_once(' ')).map(|o| o.0);
        let here: Vec<&Quest> = all.iter().copied().filter(|q| city.is_some_and(|c| q.at.contains(&c))).collect();
        if here.is_empty() { all } else { here }
    }

    pub fn info(&self, name: &str, office: Option<&str>) -> Option<Info> {
        let l = self.which(name, office);
        fn one<T: PartialEq>(mut v: impl Iterator<Item = T>) -> Option<T> {
            let a = v.next()?;
            v.all(|b| a == b).then_some(a)
        }
        // '간디아 → 간디아 서쪽 → 크레타섬 내륙' 의 마지막이 도착지
        let end = |q: &&Quest| q.to.rsplit(" → ").next().unwrap_or_default();
        (!l.is_empty()).then(|| Info { pre: one(l.iter().map(|q| q.pre)), post: one(l.iter().map(|q| q.post)), disc: one(l.iter().map(|q| q.disc)), to: one(l.iter().map(end)).filter(|t| !t.is_empty()) })
    }
}

/// 제목 줄의 글자
pub fn title_mask(g: &Rgb, (ax, ay): (i64, i64)) -> Option<Mask> {
    let m = trim_mask(&white(&g.crop(ax - 16, ay - 62, ax + 335, ay - 40)))?;
    // 기한이 있으면 오른쪽의 '잔여일수 30일' 이 이 칸까지 들어온다. 띄어쓰기(10점 안팎)보다 훨씬 넓은 빈칸이 나오면 거기까지가 이름이다
    let (mut end, mut gap) = (m.w, 0);
    for x in 0..m.w {
        gap = if (0..m.h).any(|y| m.data[y * m.w + x]) { 0 } else { gap + 1 };
        if gap == 22 {
            end = x + 1 - gap;
            break;
        }
    }
    trim_mask(&m.crop(0, 0, end as i64, m.h as i64))
}

/// no 번째 두루마리의 왼쪽 위
fn slot((ax, ay): (i64, i64), no: usize) -> (i64, i64) {
    (ax - 166 + (no as i64 - 1) / 5 * 57, ay - 40 + (no as i64 - 1) % 5 * 56)
}

/// 왼쪽 두루마리 열 개 가운데 청록 테두리를 두른 것
fn chosen(g: &Rgb, (ax, ay): (i64, i64)) -> Option<usize> {
    let teal = |x: i64, y: i64| x >= 0 && y >= 0 && x < g.w as i64 && y < g.h as i64 && matches!(g.px(x as usize, y as usize), [r, gr, b] if r < 110 && gr > 130 && b > 90 && gr > r.saturating_add(60));
    (1..=10usize)
        .map(|n| {
            let (x0, y0) = slot((ax, ay), n);
            // 테두리가 1~2점 비켜나도 되게 안팎 세 줄 가운데 가장 많은 줄
            let side = |f: &dyn Fn(i64, i64) -> (i64, i64)| (-2..=4).map(|d| (6..44).filter(|&k| { let p = f(d, k); teal(p.0, p.1) }).count()).max().unwrap_or(0);
            (n, side(&|d, k| (x0 + d, y0 + k)) + side(&|d, k| (x0 + k, y0 + d)))
        })
        .filter(|(_, c)| *c >= 50)
        .max_by_key(|(_, c)| *c)
        .map(|(n, _)| n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use recog::pngio::load_rgb;

    fn quest_png() -> Rgb {
        load_rgb(include_bytes!("../tests/quest.png")).unwrap()
    }
    fn dialog_png() -> Rgb {
        load_rgb(include_bytes!("../tests/dialog.png")).unwrap()
    }

    #[test]
    fn reads_the_quest_window() {
        let (mut rd, g) = (Reader::new(), quest_png());
        let at = rd.label(&g).expect("이름표를 못 찾음");
        println!("이름표 {at:?}");
        assert_eq!(rd.quest(&g, at), Seen { no: Some(6), name: Some("공작 목장 계획".into()), office: Some("마르세이유 모험가조합".into()) });
        assert!(rd.dialog(&g).is_none());
        assert_eq!(rd.which("공작 목장 계획", Some("마르세이유 모험가조합"))[0].calc, "인도");
    }

    /// 이미 받은 퀘스트 (사용자의 캡처. 글 칸은 다른 유저의 이름이 비쳐서 지웠다)
    #[test]
    fn knows_a_taken_quest() {
        let (mut rd, g) = (Reader::new(), load_rgb(include_bytes!("../tests/taken.png")).unwrap());
        let at = rd.label(&g).expect("이름표를 못 찾음");
        assert_eq!(rd.quest(&g, at), Seen { no: Some(1), name: Some("큰 강이라는 이름의 강".into()), office: Some("산토도밍고 모험가조합".into()) });
        let m = white(&g.crop(at.0 + 300, at.1 + 150, at.0 + 545, at.1 + 290));
        assert!(rd.sets[0].taken.iter().all(|t| find(&m, t).is_some())); // 두 조각 다 읽힌다
        assert!(rd.taken(&g, at, 1));
        // 받을 자리가 다 찬 때: '더 이상 퀘스트를 받을 수 없습니다.' 여도 1번만 받은 것이다
        let f = load_rgb(include_bytes!("../tests/full.png")).unwrap();
        let at = rd.label(&f).expect("이름표를 못 찾음");
        let q = rd.quest(&f, at);
        assert_eq!((q.no, q.name.as_deref()), (Some(1), Some("큰 강이라는 이름의 강")));
        assert_eq!((1..=10).filter(|&n| rd.taken(&f, at, n)).collect::<Vec<_>>(), [1]);
        for p in [quest_png(), load_rgb(include_bytes!("../tests/limit.png")).unwrap()] {
            let at = rd.label(&p).unwrap();
            assert!((1..=10).all(|n| !rd.taken(&p, at, n)));
        }
    }

    /// 내 퀘스트창은 읽지 않는다 (사용자의 캡처. 글 칸은 다른 유저의 이름이 비쳐서 지웠다)
    #[test]
    fn leaves_my_quests_alone() {
        let (rd, g) = (Reader::new(), load_rgb(include_bytes!("../tests/mine.png")).unwrap());
        let m = g.min_channel().lt(110.0);
        assert!(rd.sets.iter().any(|s| find(&m, &s.label).is_some())); // 같은 이름표가 있다
        assert_eq!(rd.label(&g), None);
    }

    /// 기한이 있는 퀘스트 ('잔여일수 30일')
    #[test]
    fn reads_a_quest_with_a_time_limit() {
        let (mut rd, g) = (Reader::new(), load_rgb(include_bytes!("../tests/limit.png")).unwrap());
        let at = rd.label(&g).expect("이름표를 못 찾음");
        assert_eq!(rd.quest(&g, at), Seen { no: Some(3), name: Some("모험가 조합의 고충".into()), office: Some("마르세이유 모험가조합".into()) });
        // 이름이 같은 아홉 개 가운데 마르세이유에서 받는 것
        assert_eq!(rd.which("모험가 조합의 고충", Some("마르세이유 모험가조합")).iter().map(|q| q.id).collect::<Vec<_>>(), ["q3313"]);
    }

    #[test]
    fn reads_the_dialog() {
        let (rd, g) = (Reader::new(), dialog_png());
        let (i, at) = rd.dialog(&g).expect("칸을 못 읽음");
        println!("소비하여 {at:?}");
        assert_eq!(BOXES[i], "동아프리카");
        assert!(rd.label(&g).is_none());
    }

    /// 확인 창을 스무 칸 모두 그려서 읽는다. 첫 줄은 캡처처럼 '동아프' 까지 들어가는 폭에서 바뀐다
    #[test]
    fn reads_all_twenty_boxes() {
        let rd = Reader::new();
        let mut f = Gulim::che(14).unwrap();
        for e in SPACINGS {
            for (i, b) in BOXES.iter().enumerate() {
                let c: Vec<char> = format!("의뢰알선서 10장을 소비하여 {b} 방면 퀘스트를 제시합니다.").chars().collect();
                let wide = |s: &[char]| s.iter().map(|c| if c.is_ascii() { 7 + e / 2 } else { 14 + e }).sum::<i32>();
                // '동아프' 까지는 들어가고 '동아프리' 는 안 들어가는 폭
                for more in [0, 7, 13] {
                let lim = wide(&"의뢰알선서 10장을 소비하여 동아프".chars().collect::<Vec<_>>()) + more;
                let k = (1..c.len()).rev().find(|&k| wide(&c[..k]) <= lim).unwrap();
                let mut g = Rgb::new(500, 200, vec![40; 500 * 200 * 3]);
                for (line, y) in [(&c[..k], 60usize), (&c[k..], 80)] {
                    let s: String = line.iter().collect::<String>();
                    let m = tpl(&mut f, s.trim(), e).unwrap();
                    for yy in 0..m.h {
                        for x in 0..m.w {
                            if m.at(x, yy) > 100.0 {
                                let o = ((y + yy) * 500 + 100 + x) * 3;
                                g.data[o..o + 3].fill(255);
                            }
                        }
                    }
                }
                assert_eq!(rd.dialog(&g).map(|d| BOXES[d.0]), Some(*b), "간격 {e} {i} 폭 {more}");
                }
            }
        }
    }

    /// 게임에는 괄호 없이 나오는 이름 (2027-01-03 사용자가 보낸 화면)
    #[test]
    fn reads_names_without_brackets() {
        let mut rd = Reader::new();
        let mut f = Gulim::che(14).unwrap();
        for (n, want) in [("중급 모험가과정 수료 검정 시험", vec!["q2567", "q4744", "q4997"]), ("상급 모험가과정 수료 검정 시험", vec!["q1906", "q2501", "q4559"])] {
            let m = trim_mask(&tpl(&mut f, n, 0).unwrap().gt(100.0)).unwrap();
            assert_eq!(rd.text(&m, false).as_deref(), Some(n));
            let mut ids: Vec<&str> = rd.which(n, None).iter().map(|q| q.id).collect();
            ids.sort();
            assert_eq!(ids, want);
            println!("{n} {:?}", rd.info(n, None));
        }
        if let Ok(p) = std::env::var("QUEST_SHOT") {
            let g = recog::pngio::load_rgb(&std::fs::read(p).unwrap()).unwrap();
            let t = trim_mask(&white(&g)).unwrap();
            for s in &rd.sets {
                println!("화면 {:?}", s.names.best(&t.to_gray()));
            }
        }
    }

    /// 표의 이름을 모두 그려서 다시 읽는다 (서로 헷갈리는 이름이 없는지)
    #[test]
    fn reads_every_name() {
        let mut rd = Reader::new();
        let mut f = Gulim::che(14).unwrap();
        let l: Vec<&'static str> = rd.quests.iter().map(|q| q.name).collect();
        let mut bad = vec![];
        for n in l {
            let m = trim_mask(&tpl(&mut f, n, 0).unwrap().gt(100.0)).unwrap();
            let r = rd.text(&m, false);
            if !r.as_ref().is_some_and(|r| rd.ids[r].iter().any(|&i| rd.quests[i].name == n)) {
                bad.push((n, r));
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }
}
