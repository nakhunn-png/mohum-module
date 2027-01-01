//! 메모리얼 앨범: 한 장에 나오는 앨범 네 개의 이름과 물건 그림을 읽어, 모은 물건을 모험웹의 체크 열쇠로 바꾼다.
//!
//! - 자리는 첫 앨범 첫 칸에서 잰다. 두 단이고 단 사이는 324, 칸 사이 56, 칸은 48x48 (2026-12-29 사용자 화면).
//! - 한 단에 앨범이 세 개까지 있다. 물건이 다섯 개까지인 앨범은 칸이 한 줄이라, 첫 칸의 높이가 0·105·153·209 가운데 하나다 (2026-12-31 사용자 화면 19장).
//! - 모은 칸은 회색(179) 테두리와 물건 그림, 못 모은 칸은 ? 그림이거나 반쯤 비치는 흐린 그림이다. 테두리가 온전하지 않은 칸(설명 창에 가려진 칸)은 읽지 않는다.
//! - 앨범은 이름으로 알아보고, 물건 그림이 반 넘게 맞는지 다시 본다. 그림이 자료와 다른 물건이 끼어 있어도 나머지는 읽고, 그 칸은 마우스를 올려 이름으로 적는다.
//! - 칸의 차례는 웹의 차례와 다르므로 쓰지 않는다.
//! - 그림이 거의 같은 물건은 추측하지 않는다. 마우스를 올려 설명 창에 이름이 나오면 그때 적는다.
//! - 못 모은 칸을 보고 웹의 체크를 끄지 않는다. 더하기만 한다.
use crate::atlas::{Names, ink};
use crate::guide::{self, Mark, Panel, Side};
use crate::link::Hub;
use crate::scan::Extra;
use recog::Rgb;
use recog::cv::{Gray, Mask, ncc, trim_mask};
use recog::font::Gulim;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

const TABLE: &str = include_str!("memo.tsv");
const SHEET: &[u8] = include_bytes!("memo.png");
const MISSING: &[u8] = include_bytes!("memo_q.png");
/// 게임 화면 가운데에서 첫 칸까지
const FIRST: (i64, i64) = (-250, -183);
/// 두 단 사이
const COLUMN: i64 = 324;
/// 한 단에서 앨범의 첫 줄이 올 수 있는 높이. 두 줄짜리 다음은 153, 한 줄짜리 다음은 105 부터다
const ROWS: [i64; 5] = [0, STEP, 105, 153, 209];
/// 한 장에 앨범은 여섯 개까지
const SPOTS: usize = 6;
const STEP: i64 = 56;
const SLOT: i64 = 48;
const COLS: i64 = 5;
/// 첫 칸에서 본 창의 왼쪽·위·오른쪽·아래
const WIN: (i64, i64, i64, i64) = (-124, -49, 621, 281);
/// 첫 칸에서 본 읽는 칸 (설명 창이 오른쪽 아래로 나가므로 창보다 넓게)
const PART: (i64, i64, i64, i64) = (-12, -36, 880, 330);
const NAME_OK: f64 = 0.97;
/// 첫 칸에서 본 앨범 이름의 오른쪽 끝. 그다음 점부터 앨범 단추다
const TITLE: i64 = 239;
/// 설명 창에서 이름과 오른쪽 테두리 사이의 빈 폭 (재 본 값 6)
const PAD: usize = 5;
/// 줄인 그림 12x12
const N: usize = 12;
/// 같은 그림으로 보는 평균 차이. 재 본 값은 100% 화면에서 4.1 까지, 다른 그림은 대개 15 부터
const SAME: f64 = 7.0;
/// 이름을 못 읽었을 때 그림만으로 앨범을 알아보려면 맞아야 하는 칸
const ENOUGH: usize = 3;

/// 게임 그림의 테두리가 남들과 다른 물건 (1288개 가운데 이 셋뿐. 2027-01-01 사용자: 모았는데 못 읽음).
/// 황금 사과는 빛이 테두리까지 번지고, 나머지 둘은 테두리가 어두운 회색(128)이다. 그림으로 모은 칸인지 본다
const BARE: [&str; 3] = ["황금 사과", "선원용 목조 여신상", "선원용 승리의 리본"];

struct Item {
    key: String,
    /// 게임에 나오는 그림. 이름이 같은 그림이 여럿이면 뒤의 것은 앞의 것이 안 맞을 때만 본다
    pics: Vec<usize>,
    /// 게임의 설명 창에 적히는 이름이 열쇠와 다르면 그 이름: 「파라오의 옷(소피아 각성)」은 「파라오의 옷」
    real: Option<String>,
}

impl Item {
    /// 같은 이름은 둘째부터 #2, #3 이 붙어 있다
    fn name(&self) -> &str {
        self.key.split_once('#').map_or(&self.key, |k| k.0)
    }
}

struct Album {
    id: u32,
    name: String,
    items: Vec<Item>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Slot {
    Got,
    Missing,
    /// 칸이 없거나 가려졌다
    None,
}

/// 한 자리의 칸 열 개: 칸의 모습과 모은 칸의 12x12
type Cells = Vec<(Slot, Vec<u8>)>;

/// 앨범 하나에서 읽은 것
#[derive(Debug, Default, PartialEq)]
pub struct Seen {
    /// 앨범 차례 (albums 의 자리)
    album: usize,
    /// 모은 물건 (items 의 자리)
    got: BTreeSet<usize>,
    /// 그림만으로 못 가린 칸들: (칸, 될 수 있는 물건들)
    unsure: Vec<(i64, Vec<usize>)>,
}

/// 테두리 1점을 뺀 46x46 을 12x12 로: 칸마다 걸치는 점들의 평균 (tools/mkmemo.py 의 small 과 같은 셈)
fn small(g: &Rgb, x0: i64, y0: i64) -> Vec<u8> {
    let mut o = Vec::with_capacity(N * N * 3);
    let e = |i: usize| (1 + i * 46 / N, 1 + ((i + 1) * 46).div_ceil(N));
    for j in 0..N {
        let (y1, y2) = e(j);
        for i in 0..N {
            let (x1, x2) = e(i);
            let mut s = [0u32; 3];
            for y in y1..y2 {
                for x in x1..x2 {
                    let p = g.px(x0 as usize + x, y0 as usize + y);
                    for c in 0..3 {
                        s[c] += p[c] as u32;
                    }
                }
            }
            let n = ((y2 - y1) * (x2 - x1)) as u32;
            o.extend(s.map(|v| ((v + n / 2) / n) as u8));
        }
    }
    o
}

fn gap(a: &[u8], b: &[u8]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as u32).sum::<u32>() as f64 / a.len() as f64
}

fn inside(g: &Rgb, x: i64, y: i64) -> bool {
    x >= 0 && y >= 0 && x + SLOT <= g.w as i64 && y + SLOT <= g.h as i64
}

/// 흐린 칸의 테두리: 모은 칸의 테두리가 바탕에 반쯤 비친 것. 바탕보다 밝은 회색 줄이 네 변에 고르게 있다
fn faded(g: &Rgb, x: i64, y: i64) -> bool {
    if !inside(g, x, y) || x < 1 || y < 1 {
        return false;
    }
    let sum = |x: i64, y: i64| g.px(x as usize, y as usize).iter().map(|v| *v as i64).sum::<i64>();
    let side = |f: &dyn Fn(i64) -> ((i64, i64), (i64, i64))| {
        let n = (2..SLOT - 2).filter(|k| {
            let ((x, y), (u, v)) = f(*k);
            let p = g.px(x as usize, y as usize);
            let (a, b) = (*p.iter().min().unwrap(), *p.iter().max().unwrap());
            a >= 80 && b <= 165 && b - a <= 40 && sum(x, y) > sum(u, v) + 45
        });
        n.count() as i64 * 100 >= (SLOT - 4) * 85
    };
    side(&|k| ((x + k, y), (x + k, y - 1))) && side(&|k| ((x, y + k), (x - 1, y + k))) && side(&|k| ((x + k, y), (x + k, y + 1))) && side(&|k| ((x, y + k), (x + 1, y + k)))
}

/// 모은 칸의 테두리: 네 변이 모두 밝은 회색
fn framed(g: &Rgb, x: i64, y: i64) -> bool {
    let gray = |x: i64, y: i64| {
        let p = g.px(x as usize, y as usize);
        p.iter().all(|v| v.abs_diff(179) <= 26) && p[0].abs_diff(p[2]) <= 16
    };
    let side = |f: &dyn Fn(i64) -> bool| (0..SLOT).filter(|k| f(*k)).count() as i64 * 100 >= SLOT * 92;
    inside(g, x, y) && side(&|k| gray(x + k, y)) && side(&|k| gray(x + k, y + SLOT - 1)) && side(&|k| gray(x, y + k)) && side(&|k| gray(x + SLOT - 1, y + k))
}

/// 설명 창에 나올 이름들과, 그 이름이 가리키는 물건 (items 의 자리)
type Tips = (Names, Vec<usize>);

pub struct Reader {
    albums: Vec<Album>,
    /// 그림 번호 → 12x12
    pics: Vec<Vec<u8>>,
    /// 테두리가 다른 그림들의 번호 (BARE)
    bare: Vec<usize>,
    /// ? 그림
    miss: Gray,
    font: Gulim,
    titles: Names,
    /// titles 의 자리 → 앨범 자리 (한 앨범에 표기가 여럿이다)
    of: Vec<usize>,
    /// 설명 창의 물건 이름 (못 가리는 물건들끼리만)
    tips: HashMap<Vec<usize>, Tips>,
}

impl Reader {
    pub fn new() -> Self {
        let mut albums: Vec<Album> = vec![];
        let (mut titles, mut of) = (vec![], vec![]);
        for l in TABLE.lines() {
            let p: Vec<&str> = l.split('\t').collect();
            match p[0] {
                "A" => {
                    for n in p[2].split('|') {
                        titles.push(n.to_string());
                        of.push(albums.len());
                    }
                    albums.push(Album { id: p[1].parse().unwrap(), name: p[2].split('|').next().unwrap().into(), items: vec![] });
                }
                "I" => albums.last_mut().unwrap().items.push(Item { key: p[1].into(), pics: p[2].split(',').map(|n| n.parse().unwrap()).collect(), real: p.get(3).map(|n| n.to_string()) }),
                _ => {}
            }
        }
        let g = recog::pngio::load_rgb(SHEET).expect("메모리얼 그림");
        let n = 1 + albums.iter().flat_map(|a| a.items.iter()).flat_map(|i| i.pics.iter().copied()).max().unwrap_or(0);
        let row = g.w / N;
        let pics = (0..n).map(|k| (0..N).flat_map(|y| {
            let i = ((k / row * N + y) * g.w + k % row * N) * 3;
            g.data[i..i + N * 3].to_vec()
        }).collect()).collect();
        let mut font = Gulim::che(14).expect("굴림체");
        let titles = Names::new(&mut font, titles);
        let bare = albums.iter().flat_map(|a| a.items.iter()).filter(|i| BARE.contains(&i.name())).flat_map(|i| i.pics.iter().copied()).collect();
        Reader { albums, pics, bare, miss: recog::pngio::load_rgb(MISSING).expect("? 그림").to_gray_cv(), font, titles, of, tips: HashMap::new() }
    }

    fn slot(&self, g: &Rgb, x: i64, y: i64) -> Slot {
        if !inside(g, x, y) {
            Slot::None
        } else if framed(g, x, y) || self.bare(g, x, y) {
            Slot::Got
        } else if ncc(&g.crop(x, y, x + SLOT, y + SLOT).to_gray_cv(), &self.miss) > 0.8 || faded(g, x, y) {
            Slot::Missing
        } else {
            Slot::None
        }
    }

    /// 테두리가 남들과 다른 물건을 모은 칸. 못 모은 흐린 그림은 자료와 11 넘게 다르다
    fn bare(&self, g: &Rgb, x: i64, y: i64) -> bool {
        let gray = |x: i64, y: i64| {
            let p = g.px(x as usize, y as usize);
            p.iter().all(|v| (100..=205).contains(v)) && p[0].abs_diff(p[2]) <= 16
        };
        if ![(0, 0), (SLOT - 1, 0), (0, SLOT - 1), (SLOT - 1, SLOT - 1)].iter().all(|(a, b)| gray(x + a, y + b)) {
            return false;
        }
        let d = small(g, x, y);
        self.bare.iter().any(|p| gap(&self.pics[*p], &d) <= SAME)
    }

    fn row(&self, g: &Rgb, x: i64, y: i64) -> bool {
        (0..3).all(|k| self.slot(g, x + k * STEP, y) != Slot::None)
    }

    /// 한 줄에 칸이 하나라도 보이는가 (앞의 칸이 설명 창에 가려질 수 있다)
    fn any(&self, g: &Rgb, x: i64, y: i64) -> bool {
        (0..COLS).any(|k| self.slot(g, x + k * STEP, y) != Slot::None)
    }

    /// (x, y) = 첫 앨범의 첫 칸. 앨범마다 (자리 번호, 첫 칸 x, y, 칸의 줄 수)
    fn spots(&self, g: &Rgb, x: i64, y: i64) -> Vec<(usize, i64, i64, i64)> {
        let mut o = vec![];
        for c in 0..2 {
            let x = x + c * COLUMN;
            let mut next = 0;
            for r in ROWS {
                if r < next || !self.any(g, x, y + r) {
                    continue;
                }
                let two = r + STEP <= 209 && self.any(g, x, y + r + STEP);
                o.push((c as usize * 3 + (r + 1) as usize / 105, x, y + r, if two { 2 } else { 1 }));
                // 다음 앨범은 이름이 들어갈 틈을 두고 온다
                next = r + if two { 153 } else { 97 };
            }
        }
        o
    }

    /// (x, y) = 첫 앨범의 첫 칸. 앨범이 하나라도 보이는가. 앨범에는 물건이 셋은 있다
    fn open(&self, g: &Rgb, x: i64, y: i64) -> bool {
        (0..2).any(|c| ROWS.iter().any(|r| self.row(g, x + c * COLUMN, y + r)))
    }

    /// 화면 전체에서 첫 칸 찾기: 모은 칸을 하나 찾아 거기서 왼쪽 위로 되짚는다. 앨범 이름이 가장 많이 읽히는 자리가 첫 칸이다
    fn find(&mut self, g: &Rgb) -> Option<(i64, i64)> {
        let (w, h) = (g.w as i64, g.h as i64);
        let gray = |x: i64, y: i64| g.px(x as usize, y as usize).iter().all(|v| v.abs_diff(179) <= 26);
        for y in 0..h - SLOT {
            let mut run = 0;
            for x in 0..w {
                run = if gray(x, y) { run + 1 } else { 0 };
                if run != SLOT || !framed(g, x + 1 - SLOT, y) {
                    continue;
                }
                let x = x + 1 - SLOT;
                // (읽힌 이름, 보이는 앨범) 이 가장 많은 자리. 같으면 왼쪽 위 앨범부터 있는 쪽
                let mut top = ((0, 0), None);
                for c in 0..2 {
                    for k in 0..COLS {
                        for r in ROWS.into_iter().chain([161]) {
                            let o = (x - c * COLUMN - k * STEP, y - r);
                            // 이 칸이 든 줄의 앞 세 칸이 있고 그 왼쪽에는 칸이 없어야 한다
                            if !self.row(g, x - k * STEP, y) || self.slot(g, x - (k + 1) * STEP, y) != Slot::None {
                                continue;
                            }
                            let l: Vec<_> = self.spots(g, o.0, o.1).into_iter().filter(|s| self.row(g, s.1, s.2)).collect();
                            let n = l.iter().filter(|s| self.title(g, s.1, s.2).is_some_and(|t| t.1 >= NAME_OK)).count();
                            if (n > 0 || l.len() > 1) && (n, l.len()) > top.0 {
                                top = ((n, l.len()), Some(o));
                            }
                        }
                    }
                }
                if top.1.is_some() {
                    return top.1;
                }
            }
        }
        None
    }

    fn cells(&self, g: &Rgb, x: i64, y: i64, rows: i64) -> Cells {
        (0..rows * COLS).map(|k| {
            let (x, y) = (x + k % COLS * STEP, y + k / COLS * STEP);
            let s = self.slot(g, x, y);
            (s, if s == Slot::Got { small(g, x, y) } else { vec![] })
        }).collect()
    }

    /// 앨범 이름 → 앨범 자리들 (이름은 하나뿐이지만 표기가 여럿)
    fn title(&mut self, g: &Rgb, x: i64, y: i64) -> Option<(usize, f64)> {
        let m = trim_mask(&ink(&g.crop(x - 8, y - 33, x + TITLE, y - 14)))?;
        let (i, s) = self.titles.best(&m);
        Some((self.of[i as usize], s))
    }

    /// 칸의 그림이 앨범의 어느 물건인가. 거의 같은 그림이 있으면 모두. 자료에 없는 그림이면 비어 있다
    fn like(&self, a: usize, d: &[u8]) -> Vec<usize> {
        let near = |l: Vec<f64>| {
            let b = l.iter().copied().fold(f64::MAX, f64::min);
            if b > SAME { vec![] } else { (0..l.len()).filter(|i| l[*i] <= (b * 2.0).max(b + 0.6)).collect() }
        };
        let items = &self.albums[a].items;
        let l = near(items.iter().map(|i| gap(&self.pics[i.pics[0]], d)).collect());
        if !l.is_empty() {
            return l;
        }
        near(items.iter().map(|i| i.pics[1..].iter().map(|p| gap(&self.pics[*p], d)).fold(f64::MAX, f64::min)).collect())
    }

    /// (x, y) = 앨범의 첫 칸, rows = 보이는 칸의 줄 수. 알아보지 못하면 None. told = 못 알아본 이름을 남길 곳
    fn album(&mut self, g: &Rgb, x: i64, y: i64, rows: i64, bad: &mut Option<f64>) -> Option<Seen> {
        let at = |k: i64| (x + k % COLS * STEP, y + k / COLS * STEP);
        let l: Vec<Slot> = (0..rows * COLS).map(|k| self.slot(g, at(k).0, at(k).1)).collect();
        let n = l.iter().rposition(|s| *s != Slot::None)? + 1;
        let got: Vec<(i64, Vec<u8>)> = (0..n as i64).filter(|k| l[*k as usize] == Slot::Got).map(|k| (k, small(g, at(k).0, at(k).1))).collect();
        let t = self.title(g, x, y);
        let size = |me: &Self, a: usize| n <= me.albums[a].items.len();
        let fits = |me: &Self, a: usize| size(me, a) && got.iter().all(|(_, d)| !me.like(a, d).is_empty());
        // 이름이 읽혔으면 그림은 반만 맞아도 된다 (장이 넘어가는 순간에는 이름과 그림이 따로 논다)
        let half = |me: &Self, a: usize| size(me, a) && got.iter().filter(|(_, d)| !me.like(a, d).is_empty()).count() * 2 >= got.len();
        let a = match t {
            Some((a, s)) if s >= NAME_OK && half(self, a) => a,
            _ => {
                *bad = Some(t.map_or(0.0, |t| t.1));
                // 이름이 안 읽히는 PC: 서로 다른 그림이 넉넉하고 맞는 앨범이 하나뿐이면 그것
                let many = |a: usize| got.iter().filter_map(|(_, d)| self.like(a, d).first().map(|i| self.albums[a].items[*i].pics[0])).collect::<HashSet<_>>().len() >= ENOUGH;
                let c: Vec<usize> = (0..self.albums.len()).filter(|a| self.albums[*a].items.len() == n && fits(self, *a) && many(*a)).collect();
                match c[..] {
                    [a] => a,
                    _ => return None,
                }
            }
        };
        let items = &self.albums[a].items;
        let mut s = Seen { album: a, ..Default::default() };
        if got.len() == items.len() {
            s.got = (0..items.len()).collect();
            return Some(s);
        }
        // 서로 헷갈리는 물건끼리 묶는다
        let mut groups: Vec<(BTreeSet<usize>, Vec<i64>)> = vec![];
        let mut odd = vec![];
        for (k, d) in &got {
            if self.like(a, d).is_empty() {
                odd.push(*k);
                continue;
            }
            let mut e = (self.like(a, d).into_iter().collect::<BTreeSet<_>>(), vec![*k]);
            groups.retain(|o| {
                let hit = !o.0.is_disjoint(&e.0);
                if hit {
                    e.0.extend(&o.0);
                    e.1.extend(&o.1);
                }
                !hit
            });
            groups.push(e);
        }
        for (i, k) in groups {
            if i.len() == k.len() {
                s.got.extend(i);
            } else if i.iter().map(|i| items[*i].name()).collect::<HashSet<_>>().len() == 1 {
                // 이름까지 같은 물건: 어느 것이든 같으니 앞에서부터
                s.got.extend(i.into_iter().take(k.len()));
            } else {
                let i: Vec<usize> = i.into_iter().collect();
                s.unsure.extend(k.into_iter().map(|k| (k, i.clone())));
            }
        }
        // 자료의 그림과 다른 칸: 아직 못 찾은 물건 가운데 하나다. 마우스를 올리면 이름으로 안다
        let rest: Vec<usize> = (0..items.len()).filter(|i| !s.got.contains(i)).collect();
        s.unsure.extend(odd.into_iter().map(|k| (k, rest.clone())));
        Some(s)
    }

    /// 칸 (x, y) 에 마우스를 올려 뜬 설명 창의 이름이 l 가운데 어느 물건인가. 이름은 보이는데 못 알아보면 bad 에 점수.
    /// 설명 창은 이름 길이만큼만 넓어서 그 오른쪽에는 다른 앨범의 이름·단추·그림이 있다: 물건 이름의 폭만큼만 잘라 맞춘다
    fn tip(&mut self, g: &Rgb, x: i64, y: i64, a: usize, l: &[usize], bad: &mut Option<f64>) -> Option<usize> {
        let m = ink(&g.crop(x + 25, y + 57, x + 320, y + 76));
        let cols: Vec<usize> = (0..m.w).filter(|x| (0..m.h).any(|y| m.data[y * m.w + x])).collect();
        // 이름은 늘 같은 자리에서 시작한다
        let c0 = *cols.first().filter(|c| **c <= 9)?;
        let mut key = vec![a];
        key.extend(l);
        let (items, font) = (&self.albums[a].items, &mut self.font);
        let (n, of) = self.tips.entry(key).or_insert_with(|| {
            let t: Vec<(String, usize)> = l.iter().flat_map(|i| [Some(items[*i].name().to_string()), items[*i].real.clone()].into_iter().flatten().map(move |t| (t, *i))).collect();
            (Names::new(font, t.iter().map(|t| t.0.clone()).collect()), t.iter().map(|t| t.1).collect())
        });
        // 게임 이름이 같은 다른 물건(♂·♀ 등)이 있으면 이름으로는 못 가린다
        let one = |i: usize| (!of.iter().any(|j| items[*j].name() != items[i].name() && items[*j].real.is_some() && items[*j].real == items[i].real)).then_some(i);
        // 이름이 끝난 뒤에는 설명 창의 빈 가장자리가 있다
        let ends = |c: usize| (c..(c + PAD).min(m.w)).all(|c| cols.binary_search(&c).is_err());
        let mut w: Vec<usize> = n.tpl.iter().flatten().map(|t| t.w).collect();
        w.sort_unstable_by(|a, b| b.cmp(a));
        w.dedup();
        let mut top = 0.0f64;
        for w in w.into_iter().filter(|w| c0 + w <= m.w && ends(c0 + w)) {
            let Some(c) = trim_mask(&m.crop(c0 as i64, 0, (c0 + w) as i64, m.h as i64)) else { continue };
            let (i, s) = n.best(&c);
            if s >= NAME_OK {
                return one(of[i as usize]);
            }
            top = top.max(s);
        }
        // 띄어쓰기가 자료와 다른 이름: 빈 세로줄을 빼고 맞춘다
        for (i, t) in n.tpl.iter().enumerate().flat_map(|(i, v)| v.iter().map(move |t| (i, t))) {
            let t = squeeze(&t.gt(100.0), usize::MAX);
            if t.w == 0 || cols.len() < t.w || !ends(cols[t.w - 1] + 1) {
                continue;
            }
            let s = trim_mask(&squeeze(&m, t.w)).map_or(0.0, |c| ncc(&c.to_gray(), &t.to_gray()));
            if s >= NAME_OK {
                return one(of[i]);
            }
            top = top.max(s);
        }
        *bad = Some(top);
        None
    }
}

/// 글자가 있는 세로줄만 앞에서부터 n 개까지 모은다
fn squeeze(m: &Mask, n: usize) -> Mask {
    let c: Vec<usize> = (0..m.w).filter(|x| (0..m.h).any(|y| m.data[y * m.w + x])).take(n).collect();
    Mask { w: c.len(), h: m.h, data: (0..m.h).flat_map(|y| c.iter().map(move |x| m.data[y * m.w + x])).collect() }
}

/// 창의 메모리얼 도감에 보일 것: (앨범 번호, 이름, 물건의 열쇠들)
#[allow(dead_code)] // 스캐너 창만 쓴다. 모듈은 dexdata.js
pub fn albums() -> Vec<(u32, String, Vec<String>)> {
    let mut o: Vec<(u32, String, Vec<String>)> = vec![];
    for l in TABLE.lines() {
        let p: Vec<&str> = l.split('\t').collect();
        match p[0] {
            "A" => o.push((p[1].parse().unwrap(), p[2].split('|').next().unwrap().into(), vec![])),
            "I" => o.last_mut().unwrap().2.push(p[1].into()),
            _ => {}
        }
    }
    o
}

/// 게임 창 하나(캐릭터 하나)에서 지금까지 읽은 것
#[derive(Default)]
struct Book {
    turn: u32,
    /// 앨범 자리 → 모은 물건의 자리
    got: BTreeMap<usize, BTreeSet<usize>>,
    /// 마우스를 올려 이름을 읽은 칸: (앨범, 칸) → 물건
    told: HashMap<(usize, i64), usize>,
}

/// 게임 화면에서 메모리얼 앨범 창을 찾아 따라간다
pub struct Watch {
    rd: Reader,
    /// 게임 화면 안쪽에서 첫 앨범 첫 칸의 자리
    at: Option<(i64, i64)>,
    lost: Option<Instant>,
    books: HashMap<u32, Book>,
    /// 이 장에 못 읽은 앨범이 있는 채로 읽은 횟수 (장이 넘어가는 순간은 치지 않으려고)
    unread: u32,
    /// 여섯 자리에서 마지막으로 읽은 앨범의 칸들. 이름이 설명 창에 가려도 칸이 그대로면 이미 읽은 앨범이다
    page: [Cells; SPOTS],
    /// 못 알아본 앨범 (이름 그림마다 한 번만 남긴다)
    saved: HashMap<Vec<u8>, u32>,
}

impl Watch {
    pub fn new() -> Self {
        Watch { rd: Reader::new(), at: None, lost: None, books: HashMap::new(), unread: 0, page: Default::default(), saved: HashMap::new() }
    }

    fn opened(&self, size: (i64, i64)) -> bool {
        if let Some(a) = self.at {
            crate::log(&format!("[메모리얼 앨범 찾음] 자리 {},{} · 화면 {}x{}", a.0, a.1, size.0, size.1));
        }
        self.at.is_some()
    }

    /// 한 장을 읽는다. (ox, oy) = 그림에서 첫 칸의 자리 → 새로 읽은 (앨범 번호, 열쇠들), 마우스를 올려야 하는 칸들
    fn read(&mut self, g: &Rgb, (ox, oy): (i64, i64), w: u32, turn: u32) -> (Vec<(u32, Vec<String>)>, Vec<(i64, i64)>) {
        let b = self.books.entry(w).or_default();
        if b.turn != turn {
            *b = Book { turn, ..Default::default() };
        }
        let (mut out, mut ask, mut unread) = (vec![], vec![], false);
        for (q, x, y, rows) in self.rd.spots(g, ox, oy) {
            let mut bad = None;
            let Some(mut s) = self.rd.album(g, x, y, rows, &mut bad) else {
                let c = self.rd.cells(g, x, y, rows);
                let see = |c: &Cells| c.iter().filter(|c| c.0 != Slot::None).count();
                let old = &self.page[q];
                if see(&c) >= 3 && see(&c) <= see(old) && c.iter().zip(old).all(|(a, b)| a.0 == Slot::None || a.0 == b.0 && (a.1.is_empty() || gap(&a.1, &b.1) < 1.0)) {
                    continue;
                }
                unread |= bad.is_some();
                if let Some(sc) = bad.filter(|_| self.saved.len() < 60) {
                    let c = g.crop(x - 12, y - 36, x + 5 * STEP, y + 2 * STEP);
                    let k = ink(&g.crop(x - 8, y - 33, x + TITLE, y - 14)).packbits();
                    let n = self.saved.entry(k).or_default();
                    *n += 1;
                    // 장이 넘어가는 순간일 수 있어 거듭 못 읽을 때만
                    if *n == 5 {
                        let i = self.saved.len();
                        crate::log(&format!("[못 읽음] 메모리얼 앨범 이름 ({sc:.2})"));
                        crate::save_miss(2000 + i, &c);
                    }
                }
                continue;
            };
            let a = s.album;
            let asked = ask.len();
            let c = self.rd.cells(g, x, y, rows);
            if self.page[q] != c {
                self.page[q] = c;
            }
            // 못 가린 칸: 마우스를 올려 이름을 읽은 것은 적고, 나머지는 물어본다. 이름까지 같은 물건은 어느 것이든 같으니 앞에서부터 센다
            let mut told: HashMap<usize, usize> = HashMap::new();
            for (k, l) in std::mem::take(&mut s.unsure) {
                let (sx, sy) = (x + k % COLS * STEP, y + k / COLS * STEP);
                let mut bad = None;
                if let Some(i) = self.rd.tip(g, sx, sy, a, &l, &mut bad) {
                    b.told.insert((a, k), i);
                }
                // 이름이 보이는데 못 알아본다: 원인을 보려고 그림을 남긴다
                if let Some(sc) = bad.filter(|_| self.saved.len() < 60 && !b.told.contains_key(&(a, k))) {
                    let n = self.saved.entry(ink(&g.crop(sx + 25, sy + 57, sx + 125, sy + 76)).packbits()).or_default();
                    *n += 1;
                    if *n == 5 {
                        let i = self.saved.len();
                        crate::log(&format!("[못 읽음] {} 물건 이름 ({sc:.2})", self.rd.albums[a].name));
                        crate::save_miss(2000 + i, &g.crop(sx - 12, sy - 8, sx + 320, sy + 110));
                    }
                }
                match b.told.get(&(a, k)).filter(|i| l.contains(i)) {
                    Some(i) => *told.entry(*i).or_default() += 1,
                    None => ask.push((sx, sy)),
                }
            }
            let items = &self.rd.albums[a].items;
            for (i, n) in told {
                s.got.extend((0..items.len()).filter(|j| items[*j].name() == items[i].name()).take(n));
            }
            let e = b.got.entry(a);
            let new = matches!(e, std::collections::btree_map::Entry::Vacant(_));
            let e = e.or_default();
            let n = e.len();
            e.extend(&s.got);
            if new || e.len() != n {
                let al = &self.rd.albums[a];
                let more = match ask.len() - asked {
                    0 => String::new(),
                    n => format!(" · 마우스로 확인할 칸 {n}"),
                };
                crate::log(&format!("[메모리얼] {} {}/{}{more}", al.name, e.len(), al.items.len()));
                out.push((al.id, e.iter().map(|i| al.items[*i].key.clone()).collect()));
            }
        }
        self.unread = if unread { self.unread + 1 } else { 0 };
        (out, ask)
    }

    /// (읽은 앨범, 다 모은 앨범)
    fn count(&self, w: u32) -> (usize, usize) {
        self.books.get(&w).map_or((0, 0), |b| (b.got.len(), b.got.iter().filter(|(a, g)| g.len() == self.rd.albums[**a].items.len()).count()))
    }
}

impl Extra for Watch {
    fn on(&self) -> bool {
        self.at.is_some()
    }

    fn close(&mut self) {
        if self.at.take().is_some() {
            guide::set(Default::default());
        }
        self.lost = None;
    }

    /// 창은 늘 게임 화면 가운데에 뜬다: 앨범들의 앞 세 칸 자리만 본다
    fn guess(&mut self, gr: &mut crate::grab::Grab, h: capture::Hwnd, size: (i64, i64)) -> bool {
        let (x, y) = (size.0 / 2 + FIRST.0, size.1 / 2 + FIRST.1);
        if x < 0 || y < 0 {
            return false;
        }
        let Some(g) = gr.client(h, Some((x, y, x + COLUMN + 2 * STEP + SLOT, y + 209 + SLOT))) else { return false };
        self.at = self.rd.open(&g, 0, 0).then_some((x, y));
        self.opened(size)
    }

    fn search(&mut self, g: &Rgb) -> bool {
        self.at = self.rd.find(g);
        self.opened((g.w as i64, g.h as i64))
    }

    fn step(&mut self, gr: &mut crate::grab::Grab, h: capture::Hwnd, s: f64, size: (i64, i64), w: u32, hub: &Hub) {
        let Some((ax, ay)) = self.at else { return };
        let part = ((ax + PART.0).max(0), (ay + PART.1).max(0), (ax + PART.2).min(size.0), (ay + PART.3).min(size.1));
        let o = (ax - part.0, ay - part.1);
        let Some(g) = gr.client(h, Some(part)).filter(|g| self.rd.open(g, o.0, o.1)) else {
            if self.lost.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(300) {
                self.close();
            }
            return;
        };
        self.lost = None;
        let turn = hub.turn(w);
        let (l, ask) = self.read(&g, o, w, turn);
        let n = self.count(w);
        if !l.is_empty() {
            hub.memo(w, turn, &l, n);
        }
        // 안내: 창 왼쪽에 지금까지 읽은 수, 못 가린 칸 하나에 빨간 네모
        let c = capture::client_rect_screen(h);
        let px = |v: i64| (v as f64 * s).round() as i32;
        let mut p = Panel { side: Side::Left, x: c.0 + px(ax + WIN.0 - 8), y: c.1 + px(ay + WIN.1), scale: s, ..Default::default() };
        p.title("메모리얼 앨범");
        p.row(Mark::Done, "읽은 앨범", &format!("{}개", n.0));
        p.row(Mark::Done, "다 모은 앨범", &format!("{}개", n.1));
        let mut tag = None;
        match ask.first() {
            Some((x, y)) => {
                p.text(Mark::Gap, "그림이 비슷해요");
                p.text(Mark::Gap, "네모 친 그림에");
                p.text(Mark::Gap, "마우스를 올려 주세요");
                let (x0, y0) = (px(part.0 + x - 4), px(part.1 + y - 4));
                let z = px(SLOT + 8);
                tag = Some(Panel { side: Side::Right, x: c.0 + x0, y: c.1 + y0, scale: s, frame: Some((z, z, px(2).max(2))), boxes: vec![(0, z)], ..Default::default() });
            }
            None if self.unread >= 5 => {
                p.text(Mark::Gap, "아직 못 읽은 칸이 있어요");
                p.text(Mark::Gap, "앨범 창이 다 보이게 해 주세요");
            }
            None => p.text(Mark::Todo, "다음 장으로 넘겨 주세요"),
        }
        guide::set([Some(p), None, tag]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(f: &str) -> Rgb {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../mohum-scan/tests").join(f);
        recog::pngio::load_rgb(&std::fs::read(p).unwrap()).unwrap()
    }

    /// 읽는 칸만 자른 사용자 화면에서 첫 칸의 자리
    const O: (i64, i64) = (12, 36);

    #[test]
    fn table() {
        let mut rd = Reader::new();
        assert_eq!(rd.bare.len(), BARE.len());
        assert_eq!((rd.albums.len(), rd.albums.iter().map(|a| a.items.len()).sum::<usize>()), (170, 1246));
        assert!(rd.albums.iter().all(|a| (3..=10).contains(&a.items.len())));
        // 이름이 모두 다른 앨범으로 읽히지 않는다 (글자 간격 둘 다)
        for i in 0..rd.titles.text.len() {
            for t in rd.titles.tpl[i].clone() {
                let b = rd.titles.best(&trim_mask(&t.gt(100.0)).unwrap());
                assert_eq!(rd.of[b.0 as usize], rd.of[i], "{}", rd.titles.text[i]);
            }
        }
    }

    /// 2026-12-29 사용자 화면: 네 앨범의 이름과 모은 물건. 담배 칸에 마우스가 올라가 있고 설명 창이 옆 칸 아래를 가린다
    #[test]
    fn reads_page() {
        let mut w = Watch::new();
        let g = load("memo_a.png");
        assert_eq!(w.rd.find(&g), Some(O));
        let (l, ask) = w.read(&g, O, 1, 0);
        let of = |id: u32| l.iter().find(|a| a.0 == id).map(|a| { let mut v = a.1.clone(); v.sort(); v }).unwrap_or_default();
        println!("{l:?} {ask:?}");
        assert_eq!(of(31181).len(), 6);
        assert_eq!(of(31190).len(), 6);
        assert_eq!(of(31184).len(), 3);
        assert_eq!(of(24769), ["담배", "데킬라", "땅콩", "카카오", "파인애플"]);
        assert!(ask.is_empty());
        assert_eq!(w.count(1), (4, 2));
        // 같은 장을 또 보면 새로 알릴 것이 없다. 다음 캐릭터로 넘어가면 처음부터
        assert!(w.read(&g, O, 1, 0).0.is_empty());
        assert_eq!(w.read(&g, O, 1, 1).0.len(), 4);
    }

    /// 자른 앨범 그림을 첫 칸이 (x, y) 에 오게 얹는다. 그림의 (12, 36) 이 두 줄짜리의 첫 칸이다
    fn put(to: &mut Rgb, p: &Rgb, x: i64, y: i64) {
        for j in 0..p.h {
            for i in 0..p.w {
                let k = ((y as usize - 36 + j) * to.w + x as usize - 12 + i) * 3;
                to.data[k..k + 3].copy_from_slice(&p.px(i, j));
            }
        }
    }

    /// 2026-12-30 게임에서 못 읽은 화면: 한 줄짜리 앨범은 한 줄 아래에 있다. 첫 앨범이 한 줄짜리여도 창을 찾는다
    #[test]
    fn one_row() {
        for q in 0..4 {
            let mut w = Watch::new();
            let mut g = Rgb::new(880, 366, vec![20; 880 * 366 * 3]);
            put(&mut g, &load("memo_2001.png"), O.0 + q % 2 * COLUMN, O.1 + q / 2 * 153);
            if q == 0 {
                assert!(w.rd.find(&g).is_some());
            }
            assert!(w.rd.open(&g, O.0, O.1));
            let (l, ask) = w.read(&g, O, 1, 0);
            assert_eq!((l.len(), l[0].1.len(), ask.len()), (1, 5, 0), "{l:?}");
            assert!(l[0].1.contains(&"피라루크".to_string()));
        }
        // 지도 셋은 그림이 같아 이름이 있어야 안다: 이름 자리와 칸이 바로 잡히는지
        let mut w = Watch::new();
        let g = load("memo_2004.png");
        let m = trim_mask(&ink(&g.crop(12 - 8, 36 + STEP - 33, 12 + 234, 36 + STEP - 14))).unwrap();
        println!("{:?} {}x{}", w.rd.titles.best(&m), m.w, m.h);
        let a = w.rd.albums.iter().position(|a| a.name == "초보 보물탐험(NO.3)").unwrap();
        for k in 0..3 {
            assert_eq!(w.rd.like(a, &small(&g, 12 + k * STEP, 36 + STEP)).len(), 4);
        }
        assert_eq!(w.rd.slot(&g, 12 + 3 * STEP, 36 + STEP), Slot::Missing);
        // 설명 창에 가린 앨범은 틀리게 적지 않고 못 읽었다고만 한다
        for f in ["memo_2006.png", "memo_2007.png"] {
            let mut g = Rgb::new(880, 366, vec![20; 880 * 366 * 3]);
            put(&mut g, &load(f), O.0, O.1);
            assert!(w.read(&g, O, 1, 0).0.is_empty());
            assert!(w.unread > 0, "{f}");
        }
    }

    /// 2026-12-30 게임에서 마우스를 올려도 등록되지 않은 화면 둘: 설명 창 오른쪽에 앨범 단추, 지도 그림이 있다.
    /// 글꼴이 없는 PC 에서도 보려고, 이름의 틀은 설명 글의 둘째 줄에 나오는 같은 이름에서 뜬다
    #[test]
    fn real_tips() {
        let full = |m: &Mask| Gray { w: m.w, h: m.h, data: m.data.iter().map(|v| if *v { 255.0 } else { 0.0 }).collect() };
        let mut w = Watch::new();
        let g = load("memo_tip_b.png");
        let a = w.rd.albums.iter().position(|a| a.name == "초보 보물탐험(NO.1)").unwrap();
        let l: Vec<usize> = (0..7).collect();
        let (x, y) = (O.0 + 2 * STEP, O.1 + 153);
        let line = trim_mask(&ink(&g.crop(x + 14, y + 96, x + 121, y + 112))).unwrap();
        let mut key = vec![a];
        key.extend(&l);
        let mut f = Gulim::che(14).unwrap();
        let mut n = Names::new(&mut f, l.iter().map(|i| w.rd.albums[a].items[*i].name().to_string()).collect());
        n.tpl.iter_mut().enumerate().filter(|(i, _)| *i < 3).for_each(|(_, t)| *t = vec![full(&line)]);
        w.rd.tips.insert(key, (n, l.clone()));
        assert_eq!(w.rd.tip(&g, x, y, a, &l, &mut None), Some(0));
        // 마우스가 없는 칸에서는 읽지 않는다
        for k in [0, 1] {
            assert_eq!(w.rd.tip(&g, O.0 + k * STEP, y, a, &l, &mut None), None);
        }
        // 그림감정술: 오른쪽 앨범 단추를 빼고 이름 68점만 남는다
        let g = load("memo_tip_a.png");
        let a = w.rd.albums.iter().position(|a| a.name == "모험가 입문서").unwrap();
        let (x, y) = (O.0 + COLUMN + STEP, O.1 + STEP);
        let m = ink(&g.crop(x + 25, y + 57, x + 320, y + 76));
        let name = trim_mask(&m.crop(0, 0, 80, 19)).unwrap();
        let l: Vec<usize> = (0..10).filter(|i| ![3, 4].contains(i)).collect();
        let mut key = vec![a];
        key.extend(&l);
        let mut n = Names::new(&mut f, l.iter().map(|i| w.rd.albums[a].items[*i].name().to_string()).collect());
        n.tpl[0] = vec![full(&name)];
        w.rd.tips.insert(key, (n, l.clone()));
        // 0.7.8 까지는 오른쪽 단추까지 이름으로 보았다
        assert_eq!((name.w, trim_mask(&m).unwrap().w), (68, 192));
        assert_eq!(w.rd.tip(&g, x, y, a, &l, &mut None).map(|i| w.rd.albums[a].items[i].name()), Some("그림감정술"));
    }

    /// 진짜 화면 둘 위에, 헷갈리는 물건이 있는 앨범을 네 자리마다 그리고 칸마다 설명 창을 띄운다.
    /// 설명 창은 이름 폭만큼만 넓고 그 밖에는 진짜 화면이 그대로 있다. 하나도 빠지거나 틀리지 않아야 한다
    #[test]
    fn every_tip() {
        let mut w = Watch::new();
        let mut f = Gulim::che(14).unwrap();
        let (mut tips, mut albums) = (0, 0);
        for a in 0..w.rd.albums.len() {
            let n = w.rd.albums[a].items.len();
            let half: Vec<usize> = (0..n - 1).collect();
            let base = load("memo_a.png");
            let one = page(&w.rd, &base, a, &half, None);
            if w.read(&one, O, 1, a as u32 + 1).1.is_empty() {
                continue;
            }
            albums += 1;
            let q = (a % 4) as i64;
            let mut real = load(if a % 8 < 4 { "memo_tip_a.png" } else { "memo_tip_b.png" });
            let (ox, oy) = (O.0 + q % 2 * COLUMN, O.1 + q / 2 * 153);
            for y in -36..STEP * 2 {
                for x in -12..5 * STEP + 6 {
                    let c = one.px((O.0 + x) as usize, (O.1 + y) as usize);
                    let i = ((oy + y) as usize * real.w + (ox + x) as usize) * 3;
                    real.data[i..i + 3].copy_from_slice(&c);
                }
            }
            let low = if n <= COLS as usize { STEP } else { 0 };
            for (k, i) in half.iter().enumerate() {
                let mut g = real.clone();
                let (x, y) = (ox + k as i64 % COLS * STEP, oy + low + k as i64 / COLS * STEP);
                let m = f.render(w.rd.albums[a].items[*i].name(), 0, 0).unwrap();
                for yy in 54..84 {
                    for xx in 2..29 + m.w as i64 + 7 {
                        let (cx, cy) = (xx - 29, yy - 60);
                        let on = cx >= 0 && cy >= 0 && (cx as usize) < m.w && (cy as usize) < m.h && m.at(cx as usize, cy as usize) > 100.0;
                        if y + yy < g.h as i64 && x + xx < g.w as i64 {
                            let i = ((y + yy) as usize * g.w + (x + xx) as usize) * 3;
                            g.data[i..i + 3].copy_from_slice(&if on { [255; 3] } else { [22, 26, 50] });
                        }
                    }
                }
                w.read(&g, O, 1, a as u32 + 1);
                tips += 1;
            }
            let got: Vec<&str> = w.books[&1].got[&a].iter().map(|i| w.rd.albums[a].items[*i].name()).collect();
            let mut real: Vec<&str> = half.iter().map(|i| w.rd.albums[a].items[*i].name()).collect();
            real.sort();
            let mut got = got;
            got.sort();
            assert_eq!(got, real, "{} 자리 {q}", w.rd.albums[a].name);
        }
        println!("헷갈리는 앨범 {albums} · 설명 창 {tips}");
        assert!(albums >= 20);
    }

    /// 읽은 앨범의 이름을 나중에 설명 창이 가려도 못 읽은 앨범으로 치지 않는다
    #[test]
    fn covered_later() {
        let mut w = Watch::new();
        let g = load("memo_a.png");
        w.read(&g, O, 1, 0);
        let mut h = g.clone();
        for y in O.1 + 153 - 45..O.1 + 153 - 8 {
            for x in O.0..O.0 + 300 {
                let i = (y as usize * h.w + x as usize) * 3;
                h.data[i..i + 3].copy_from_slice(&if (x + y) % 5 == 0 { [255; 3] } else { [22, 26, 50] });
            }
        }
        w.read(&h, O, 1, 0);
        assert_eq!(w.unread, 0);
        assert_eq!(w.count(1), (4, 2));
    }

    /// 다른 화면(앨범 하나를 연 창)의 물건 열 개도 모두 제 물건으로 읽힌다
    #[test]
    fn reads_icons_elsewhere() {
        let rd = Reader::new();
        let g = load("memo_b.png");
        let a = rd.albums.iter().position(|a| a.name == "오스만권의 명산품").unwrap();
        let l: Vec<&str> = (0..10).map(|k| {
            let i = rd.like(a, &small(&g, k % 5 * STEP, k / 5 * STEP));
            assert_eq!(i.len(), 1, "{k} {i:?}");
            rd.albums[a].items[i[0]].name()
        }).collect();
        assert_eq!(l, ["말린 무화과", "캐비아", "콜치캄", "몰약", "잇꽃", "수선화", "다마스크 직물", "터키 융단", "다마스커스 소드", "파피루스"]);
    }

    /// 줄이면 자료의 12x12 가 되는 48x48 그림 (테두리까지)
    fn grow(d: &[u8]) -> Rgb {
        let mut g = Rgb::new(48, 48, vec![179; 48 * 48 * 3]);
        let cell = |v: usize| (v - 1) * N / 46;
        let mut f = vec![0f64; 48 * 48 * 3];
        for step in 0..12 {
            let e: Vec<f64> = if step == 0 { d.iter().map(|v| *v as f64).collect() } else { small(&g, 0, 0).iter().zip(d).map(|(a, b)| *b as f64 - *a as f64).collect() };
            for (y, x, c) in (1..47).flat_map(|y| (1..47).flat_map(move |x| (0..3).map(move |c| (y, x, c)))) {
                let i = (y * 48 + x) * 3 + c;
                f[i] += e[(cell(y) * N + cell(x)) * 3 + c];
                g.data[i] = f[i].clamp(0.0, 255.0) as u8;
            }
        }
        g
    }

    /// 그린 앨범 한 장
    fn page(rd: &Reader, base: &Rgb, a: usize, got: &[usize], tip: Option<(usize, usize)>) -> Rgb {
        let mut g = base.clone();
        let n = rd.albums[a].items.len();
        let top = O.1 + if n <= COLS as usize { STEP } else { 0 };
        let mut put = |x: i64, y: i64, c: [u8; 3]| g.data[(y as usize * base.w + x as usize) * 3..][..3].copy_from_slice(&c);
        for y in 0..330 {
            for x in 0..880 {
                put(x, y, [10, 20, 60]);
            }
        }
        for k in 0..n as i64 {
            let (x0, y0) = (O.0 + k % COLS * STEP, top + k / COLS * STEP);
            let pic = got.get(k as usize).map(|i| grow(&rd.pics[rd.albums[a].items[*i].pics[0]]));
            for y in 0..SLOT {
                for x in 0..SLOT {
                    let c = pic.as_ref().map_or([rd.miss.at(x as usize, y as usize) as u8; 3], |p| p.px(x as usize, y as usize));
                    put(x0 + x, y0 + y, c);
                }
            }
        }
        let mut f = Gulim::che(14).unwrap();
        let mut text = |t: &str, x0: i64, y0: i64| {
            let m = f.render(t, 0, 0).unwrap();
            let y0 = y0 + (19 - m.h as i64) / 2;
            for y in 0..m.h {
                for x in 0..m.w {
                    if m.at(x, y) > 100.0 {
                        put(x0 + x as i64, y0 + y as i64, [255; 3]);
                    }
                }
            }
        };
        text(&rd.albums[a].name, O.0 - 7, top - 33);
        if let Some((k, i)) = tip {
            let (x, y) = (O.0 + k as i64 % COLS * STEP, top + k as i64 / COLS * STEP);
            text(rd.albums[a].items[i].name(), x + 28, y + 57);
        }
        g
    }

    /// 앨범 170개를 하나씩, 물건을 반만 모은 것과 다 모은 것으로. 틀리게 적는 것이 하나도 없어야 한다
    #[test]
    fn every_album() {
        let mut w = Watch::new();
        let base = load("memo_a.png");
        let (mut sure, mut all, mut asked) = (0, 0, 0);
        for a in 0..w.rd.albums.len() {
            let n = w.rd.albums[a].items.len();
            // 게임의 차례는 웹과 다르다: 뒤섞는다
            let mix: Vec<usize> = (0..n).map(|k| (k * 7 + a) % n).collect::<Vec<_>>();
            let mix: Vec<usize> = if mix.iter().collect::<HashSet<_>>().len() == n { mix } else { (0..n).rev().collect() };
            let half = &mix[..n.div_ceil(2)];
            let id = w.rd.albums[a].id;
            let g = page(&w.rd, &base, a, half, None);
            let (l, ask) = w.read(&g, O, a as u32 + 1, 0);
            let name = |i: usize| w.rd.albums[a].items[i].name().to_string();
            let real: Vec<String> = half.iter().map(|i| name(*i)).collect();
            assert_eq!(l.iter().map(|x| x.0).collect::<Vec<_>>(), [id], "{}", w.rd.albums[a].name);
            for k in &l[0].1 {
                let b = k.split_once('#').map_or(k.as_str(), |k| k.0);
                assert!(real.iter().any(|r| r == b), "{} {k} {real:?}", w.rd.albums[a].name);
            }
            assert_eq!(l[0].1.len() + ask.len(), half.len(), "{}", w.rd.albums[a].name);
            (sure, all, asked) = (sure + l[0].1.len(), all + half.len(), asked + (!ask.is_empty()) as u32);
            // 못 가린 칸에 마우스를 올리면 다 가려진다
            if !ask.is_empty() {
                for (k, i) in half.iter().enumerate() {
                    let g = page(&w.rd, &base, a, half, Some((k, *i)));
                    w.read(&g, O, a as u32 + 1, 0);
                }
                assert_eq!(w.books[&(a as u32 + 1)].got[&a].len(), half.len(), "{}", w.rd.albums[a].name);
            }
            // 다 모으면 그림이 비슷해도 모두
            let g = page(&w.rd, &base, a, &mix, None);
            let (l, ask) = w.read(&g, O, 1000 + a as u32, 0);
            assert!(l[0].1.len() == n && ask.is_empty(), "{}", w.rd.albums[a].name);
        }
        println!("반만 모은 앨범에서 바로 읽은 물건 {sure}/{all} · 마우스를 올려야 하는 앨범 {asked}");
    }

    /// 게임의 다른 화면을 메모리얼로 잘못 보지 않는다
    #[test]
    fn not_elsewhere() {
        let mut rd = Reader::new();
        for f in ["list_a.png", "list_b.png", "cats.png", "atlas_a.png", "atlas_b.png"] {
            assert_eq!(rd.find(&load(f)), None, "{f}");
        }
    }

    /// 2026-12-31 사용자가 못 읽는다고 알려 준 화면들 (앨범 창만 자른 것). 앨범마다 모은 물건이 빠짐없이, 틀림없이 읽힌다.
    /// memo_pages.tsv: 그림 번호, 앨범 번호, 이름, 모은 물건들. 물건은 게임 원본 아이콘과 한 점도 다르지 않은 것으로 정했다
    #[test]
    fn reported_pages() {
        let mut pages: BTreeMap<&str, Vec<Vec<&str>>> = BTreeMap::new();
        for l in include_str!("../../mohum-scan/tests/memo_pages.tsv").lines() {
            let p: Vec<&str> = l.split('\t').collect();
            pages.entry(p[0]).or_default().push(p[1..].to_vec());
        }
        for (n, want) in pages {
            let mut w = Watch::new();
            let g = load(&format!("memo_p{n}.png"));
            assert_eq!(w.rd.find(&g), Some(O), "{n}");
            assert!(w.rd.open(&g, O.0, O.1));
            let (l, ask) = w.read(&g, O, 1, 0);
            assert!(ask.is_empty() && w.unread == 0 && l.len() == want.len(), "{n} {l:?} {ask:?}");
            for a in want {
                let mut got = l.iter().find(|x| x.0.to_string() == a[0]).unwrap_or_else(|| panic!("{n} {}", a[1])).1.clone();
                let mut real = a[2..].to_vec();
                got.sort();
                real.sort();
                assert_eq!(got, real, "{n} {}", a[1]);
            }
        }
    }

    /// 테두리가 다른 물건을 아직 못 모아 흐리게 보일 때는 모은 것으로 치지 않는다
    #[test]
    fn bare_faded() {
        let rd = Reader::new();
        let g = load("memo_p15.png");
        let h = load("memo_p16.png");
        for (g, x, y) in [(&g, O.0 + COLUMN + 3 * STEP, O.1 + STEP), (&h, O.0 + STEP, O.1 + STEP), (&h, O.0 + STEP, O.1 + 153 + STEP)] {
            assert_eq!(rd.slot(g, x, y), Slot::Got);
            for back in [[20u32, 30, 90], [40, 40, 60], [10, 15, 40]] {
                for t in [40u32, 50, 60] {
                    let mut f = g.clone();
                    f.data.chunks_exact_mut(3).for_each(|p| (0..3).for_each(|c| p[c] = ((p[c] as u32 * t + back[c] * (100 - t)) / 100) as u8));
                    assert_ne!(rd.slot(&f, x, y), Slot::Got, "{x},{y} {back:?} {t}");
                }
            }
        }
    }

    /// 자료에 없는 그림이 한 칸 있어도 앨범의 나머지는 읽고, 그 칸은 설명 창의 이름으로 적는다
    #[test]
    fn odd_icon() {
        let mut w = Watch::new();
        let base = load("memo_a.png");
        let w0 = base.w;
        let a = w.rd.albums.iter().position(|a| a.name == "예지의 등불 기록").unwrap();
        let i = w.rd.albums[a].items.iter().position(|i| i.key == "파라오의 옷(소피아 각성)").unwrap();
        let all: Vec<usize> = (0..6).chain([6]).collect();
        let half: Vec<usize> = [i].into_iter().chain(all.into_iter().filter(|k| *k != i)).take(5).collect();
        let paint = |g: &mut Rgb| (O.1 + 6..O.1 + 42).for_each(|y| (O.0 + 6..O.0 + 42).for_each(|x| g.data[(y as usize * w0 + x as usize) * 3..][..3].copy_from_slice(&[255, 0, 255])));
        let mut g = page(&w.rd, &base, a, &half, None);
        paint(&mut g);
        let (l, ask) = w.read(&g, O, 1, 0);
        assert_eq!((l[0].1.len(), ask), (4, vec![O]));
        // 게임의 설명 창에는 「파라오의 옷」이라고만 적힌다
        let m = Gulim::che(14).unwrap().render("파라오의 옷", 0, 0).unwrap();
        for y in 54..84 {
            for x in 2..29 + m.w as i64 + 7 {
                let (cx, cy) = (x - 29, y - 60);
                let on = cx >= 0 && cy >= 0 && (cx as usize) < m.w && (cy as usize) < m.h && m.at(cx as usize, cy as usize) > 100.0;
                g.data[((O.1 + y) as usize * w0 + (O.0 + x) as usize) * 3..][..3].copy_from_slice(&if on { [255; 3] } else { [22, 26, 50] });
            }
        }
        let (l, ask) = w.read(&g, O, 1, 0);
        assert!(ask.is_empty() && l[0].1.len() == 5 && l[0].1.contains(&"파라오의 옷(소피아 각성)".to_string()), "{l:?}");
    }

    #[test]
    fn speed() {
        let mut w = Watch::new();
        let g = load("memo_a.png");
        w.read(&g, O, 1, 0);
        let t = Instant::now();
        for _ in 0..50 {
            assert!(w.rd.open(&g, O.0, O.1));
            w.read(&g, O, 1, 0);
        }
        let ms = t.elapsed().as_secs_f64() * 20.0;
        println!("한 장 {ms:.2}ms");
        assert!(ms < 15.0);
    }
}
