//! 발견물 분류 화면 안내(HUD) (2026-12-24 사용자): 분류마다 망원경 옆 숫자와 스캐너가 읽은 수를 견줘 왼쪽에 목록, 오른쪽에 할 일, 다음에 열 분류에 네모 테두리.
//! 자리는 '미보고수' 글자의 왼쪽 위에서 잰다 (캡처 3장에서 같음). 한 화면에 4줄, 줄 높이 56px.
use crate::guide::{self, Mark, Panel, Side};
use crate::link::Hub;
use crate::read::Reader;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const ROWS: usize = 4;
/// 첫 줄의 위, 줄 높이, 줄의 왼쪽·오른쪽 끝
pub const TOP: i64 = -24;
pub const ROW: i64 = 56;
pub const X: (i64, i64) = (-354, -104);
/// 창 테두리 (왼쪽, 위, 오른쪽, 아래)
const WIN: (i64, i64, i64, i64) = (-374, -66, 137, 240);

#[derive(Clone, PartialEq, Debug, Default)]
pub struct View {
    /// 보이는 줄: 분류와 망원경 옆 숫자
    pub rows: [Option<(&'static str, Option<u32>)>; ROWS],
    /// 고른 줄
    pub pick: Option<usize>,
    pub total: Option<u32>,
}

/// 줄 k 를 두르는 테두리. 글자를 읽는 칸 바깥이다
fn frame(k: usize, (ax, ay): (i64, i64), s: f64) -> Panel {
    let px = |v: i64| (v as f64 * s).round() as i32;
    let y = ay + TOP + k as i64 * ROW;
    let (x0, y0, x1, y1) = (px(ax + X.0 - 4), px(y - 2), px(ax + X.1 + 5), px(y + ROW + 2));
    Panel { side: Side::Right, x: x0, y: y0, scale: s, frame: Some((x1 - x0, y1 - y0, px(2).max(2))), ..Default::default() }
}

/// 보이는 차례를 이어 붙여 게임의 분류 차례를 알아 간다
fn learn(order: &mut Vec<&'static str>, v: &View) {
    let l: Vec<&'static str> = v.rows.iter().flatten().map(|r| r.0).collect();
    if order.is_empty() {
        order.extend(l.first());
    }
    for _ in 0..ROWS {
        for p in l.windows(2) {
            match (order.iter().position(|c| *c == p[0]), order.iter().position(|c| *c == p[1])) {
                (Some(i), None) => order.insert(i + 1, p[1]),
                (None, Some(i)) => order.insert(i, p[0]),
                _ => {}
            }
        }
    }
    for c in l {
        if !order.contains(&c) {
            order.push(c);
        }
    }
}

/// 이름이 같은 발견물이 있을 때 띄우는 말 (2026-12-24 사용자)
pub fn click(n: &str) -> String {
    let end = n.chars().last().map_or(0, |c| c as u32);
    let jo = if (0xAC00..=0xD7A3).contains(&end) && (end - 0xAC00) % 28 > 0 { "은" } else { "는" };
    format!("{n}{jo} 직접 클릭해 주세요")
}

/// 목록에서 클릭해야 하는 줄마다 두르는 빨간 네모 (2026-12-24 사용자). (x, y) = 목록 그림의 왼쪽 위(화면 좌표), rows = 줄의 (왼쪽, 오른쪽, 위)
pub fn red((x, y): (i32, i32), s: f64, rows: &[(i64, i64, i64)]) -> Option<Panel> {
    let px = |v: i64| (v as f64 * s).round() as i32;
    let (x0, x1, y0) = (rows.first()?.0, rows[0].1 + 1, rows.iter().map(|r| r.2).min()? - 1);
    // 줄의 위아래 글자가 없는 점에만 그린다 (read::unframe)
    let boxes: Vec<(i32, i32)> = rows.iter().map(|r| (px(r.2 - 1) - px(y0), px(r.2 + 19) - px(y0))).collect();
    let h = boxes.iter().map(|b| b.1).max()?;
    Some(Panel { side: Side::Right, x: x + px(x0), y: y + px(y0), scale: s, frame: Some((px(x1) - px(x0), h, px(2).max(2))), boxes, ..Default::default() })
}

/// 이름이 같은 것들이나 본 줄이 모두 인식되었으면 더 알리지 않는다
pub fn clear(hub: &Hub, rd: &Reader, w: u32, cat: &str) {
    for n in hub.cat(w, cat).2 {
        if hub.has(w, &rd.same(&n, cat)) || hub.settled(w, cat, &n) {
            hub.same(w, cat, &n, false);
        }
    }
}

/// 덜 읽은 분류에 붙이는 말
fn short(p: &mut Panel, got: usize, n: u32, same: &[String]) {
    p.text(Mark::Gap, &format!("{got}개만 인식되었어요."));
    p.text(Mark::Gap, &format!("{}개가 미인식되었어요.", n as usize - got));
    for s in same.iter().take(4) {
        p.text(Mark::Part, &click(s));
    }
}

/// 목록을 읽는 동안 목록 창 왼쪽에 띄우는 안내. 게임에 적힌 수를 아직 못 봤으면 없다
pub fn beside_list(hub: &Hub, w: u32, cat: &str) -> Option<Panel> {
    let (got, n, same) = hub.cat(w, cat);
    let n = n?;
    let mut p = Panel { side: Side::Left, ..Default::default() };
    p.title(&format!("{} {} / {n}", name(cat), got.min(n as usize)));
    if got >= n as usize {
        p.text(Mark::Done, &format!("{n}개가 모두 인식되었어요!"));
    } else {
        short(&mut p, got, n, &same);
    }
    Some(p)
}

fn name(c: &str) -> String {
    c.replace('-', "·")
}

/// 왼쪽(분류 목록)·오른쪽(할 일) 안내와 다음에 열 분류가 보이는 줄
pub fn panels(hub: &Hub, w: u32, order: &[&'static str], v: &View) -> (Panel, Panel, Option<usize>) {
    let st: Vec<_> = order.iter().filter_map(|c| { let (g, n, s) = hub.cat(w, c); n.map(|n| (*c, g, n, s)) }).collect();
    let done = |x: &(&str, usize, u32, Vec<String>)| x.1 >= x.2 as usize;
    let pick = v.pick.and_then(|k| v.rows[k]).and_then(|r| st.iter().find(|x| x.0 == r.0));
    // 고른 분류를 덜 읽었으면 그것부터, 아니면 위에서부터 덜 읽은 것
    let next = pick.filter(|x| x.1 > 0 && !done(x)).or_else(|| st.iter().find(|x| !done(x)));
    let whole = v.total.is_some_and(|t| st.iter().map(|x| x.2).sum::<u32>() >= t);

    let mut l = Panel { side: Side::Left, ..Default::default() };
    l.title(&format!("발견물 분류 {}/{}", st.iter().filter(|x| done(x)).count(), st.len()));
    for x in &st {
        let tail = if done(x) { format!("{}개", x.2) } else { format!("{} / {}", x.1, x.2) };
        let mark = if done(x) { Mark::Done } else if next.is_some_and(|n| n.0 == x.0) { Mark::Now } else if x.1 > 0 { Mark::Gap } else { Mark::Todo };
        l.row(mark, &name(x.0), &tail);
    }
    if !whole {
        l.text(Mark::Todo, "아래에 더 있어요");
    }

    let mut p = Panel { side: Side::Right, ..Default::default() };
    if let Some(x) = pick {
        if done(x) && x.2 > 0 {
            p.title(&name(x.0));
            p.text(Mark::Done, &format!("{}개가 모두 인식되었어요!", x.2));
        } else if x.1 > 0 {
            p.title(&name(x.0));
            short(&mut p, x.1, x.2, &x.3);
        }
    }
    let mut at = None;
    match next {
        Some(n) => {
            at = v.rows.iter().position(|r| r.is_some_and(|r| r.0 == n.0));
            p.text(Mark::Now, &format!("▶ {}", name(n.0)));
            if at.is_some() {
                p.text(Mark::Todo, "[리스트표시]로 열고 나서");
                p.text(Mark::Todo, "마우스 휠로 스크롤하세요");
                p.wheel = Some(true);
            } else {
                let first = v.rows.iter().flatten().filter_map(|r| order.iter().position(|c| *c == r.0)).min();
                let down = order.iter().position(|c| *c == n.0) > first;
                p.text(Mark::Todo, if down { "휠을 아래로 돌려" } else { "휠을 위로 돌려" });
                p.text(Mark::Todo, "이 분류를 찾아 주세요");
                p.wheel = Some(down);
            }
        }
        None if whole => p.text(Mark::Done, "모든 분류가 다 인식되었어요!"),
        None => {
            p.text(Mark::Todo, "휠을 아래로 돌려");
            p.text(Mark::Todo, "다음 분류를 보여 주세요");
            p.wheel = Some(true);
        }
    }
    (l, p, at)
}

/// 게임 화면에서 분류 창을 따라간다
#[derive(Default)]
pub struct Watch {
    at: Option<(i64, i64)>,
    /// 지난번에 찾은 (화면 크기, 자리): 창은 늘 같은 자리에 뜬다
    home: Option<((i64, i64), (i64, i64))>,
    lost: Option<Instant>,
    last: View,
    order: HashMap<u32, Vec<&'static str>>,
}

impl Watch {
    pub fn on(&self) -> bool {
        self.at.is_some()
    }

    pub fn close(&mut self) {
        if self.at.take().is_some() {
            guide::set(Default::default());
        }
        (self.lost, self.last) = (None, View::default());
    }

    pub fn found(&mut self, at: (i64, i64), size: (i64, i64)) {
        (self.at, self.home) = (Some(at), Some((size, at)));
    }

    /// 지난번 자리에 다시 떴나
    pub fn guess(&mut self, gr: &mut crate::grab::Grab, h: capture::Hwnd, size: (i64, i64), rd: &Mutex<Reader>) -> bool {
        let Some((x, y)) = self.home.filter(|o| o.0 == size).map(|o| o.1) else { return false };
        let hit = gr.client(h, Some((x - 2, y - 2, x + 70, y + 18))).is_some_and(|g| rd.lock().unwrap().unrep(&g).is_some());
        if hit {
            self.at = Some((x, y));
        }
        hit
    }

    /// 분류 화면이 안 보이면 false: 바로 목록이 열렸는지 볼 수 있게 (2026-12-24 사용자: 안내가 늦게 바뀜)
    pub fn step(&mut self, gr: &mut crate::grab::Grab, h: capture::Hwnd, s: f64, size: (i64, i64), w: u32, hub: &Hub, rd: &Mutex<Reader>) -> bool {
        let Some((ax, ay)) = self.at else { return false };
        let part = ((ax + WIN.0).max(0), (ay + WIN.1).max(0), (ax + WIN.2).min(size.0), (ay + WIN.3).min(size.1));
        let near = (ax - part.0, ay - part.1);
        let g = gr.client(h, Some(part));
        let v = g.as_ref().and_then(|g| rd.lock().unwrap().cats(g, near));
        let Some(v) = v else {
            // 분류 이름까지 없으면 창이 바뀐 것이다. 이 안내가 목록의 제목을 가리므로 바로 지운다
            if g.is_some_and(|g| !rd.lock().unwrap().cats_left(&g, near)) || self.lost.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(150) {
                self.close();
            }
            return false;
        };
        self.lost = None;
        // 화면이 바뀌는 순간에 잘못 읽지 않게, 잇달아 두 장이 같을 때만 쓴다
        if self.last != v {
            self.last = v;
            return true;
        }
        if let Some(t) = v.total.filter(|t| hub.total(w, *t)) {
            crate::log(&format!("[발견 수] 게임에 적힌 전체 {t}개"));
        }
        for (c, n) in v.rows.iter().flatten().filter_map(|r| r.1.map(|n| (r.0, n))) {
            if hub.need(w, c, n) {
                crate::log(&format!("[분류] {c} 게임 {n}개 · 읽음 {}개", hub.cat(w, c).0));
            }
        }
        let order = self.order.entry(w).or_default();
        learn(order, &v);
        let (mut l, mut r, at) = panels(hub, w, order, &v);
        let o = capture::client_rect_screen(h);
        let px = |v: i64| (v as f64 * s).round() as i32;
        for (p, x) in [(&mut l, ax + WIN.0 - 8), (&mut r, ax + WIN.2 + 8)] {
            (p.x, p.y, p.scale) = (o.0 + px(x), o.1 + px(ay + WIN.1), s);
        }
        let tag = at.map(|k| {
            let p = frame(k, (ax, ay), s);
            Panel { x: o.0 + p.x, y: o.1 + p.y, ..p }
        });
        guide::set([Some(l), Some(r), tag]);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recog::Rgb;

    fn load(f: &str) -> Rgb {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(f);
        recog::pngio::load_rgb(&std::fs::read(p).unwrap()).unwrap()
    }

    fn view(rd: &Reader, g: &Rgb) -> View {
        rd.cats(g, rd.unrep(g).expect("미보고수")).unwrap()
    }

    #[test]
    fn reads_rows() {
        let rd = Reader::new();
        let v = view(&rd, &load("cats.png"));
        assert_eq!(v.rows, [Some(("사적", Some(24))), Some(("종교건축물", Some(14))), Some(("역사유물", None)), Some(("종교유물", Some(54)))]); // 셋째 줄 숫자는 캡처에서 가려져 있다
        assert_eq!((v.pick, v.total), (Some(0), Some(1231)));
        let v = view(&rd, &load("cats_b.png"));
        assert_eq!(v.rows, [Some(("역사유물", Some(3))), Some(("종교유물", Some(2))), Some(("미술품", Some(3))), Some(("보물", Some(2)))]);
        assert_eq!((v.pick, v.total), (Some(2), Some(168)));
        // 사용자가 새로 준 캡처 (저장소에는 넣지 않음)
        if let Ok(f) = std::env::var("CATS_IN") {
            let v = view(&rd, &recog::pngio::load_rgb(&std::fs::read(f).unwrap()).unwrap());
            println!("{v:?}");
            assert_eq!(v.rows, [Some(("사적", Some(24))), Some(("종교건축물", Some(14))), Some(("역사유물", Some(79))), Some(("종교유물", Some(54)))]);
        }
    }

    /// 테두리가 화면 복사에 찍혀도 똑같이 읽는다
    #[test]
    fn frame_does_not_disturb() {
        let rd = Reader::new();
        for f in ["cats.png", "cats_b.png"] {
            let g = load(f);
            let (at, want) = (rd.unrep(&g).unwrap(), view(&rd, &g));
            for k in 0..ROWS {
                let (mut c, p) = (g.clone(), frame(k, at, 1.0));
                let (w, h, t) = p.frame.unwrap();
                for y in 0..h {
                    for x in (0..w).filter(|x| y < t || y >= h - t || *x < t || *x >= w - t) {
                        let i = ((p.y + y) as usize * c.w + (p.x + x) as usize) * 3;
                        c.data[i..i + 3].copy_from_slice(&guide::FRAME);
                    }
                }
                assert_eq!(view(&rd, &c), want, "{f} {k}");
            }
        }
    }

    #[test]
    fn learns_order() {
        let v = |l: [&'static str; 4]| View { rows: l.map(|c| Some((c, Some(1)))), ..Default::default() };
        let mut o = vec![];
        for l in [["역사유물", "종교유물", "미술품", "보물"], ["보물", "화석", "식물", "곤충"], ["사적", "종교건축물", "역사유물", "종교유물"]] {
            learn(&mut o, &v(l));
        }
        assert_eq!(o, ["사적", "종교건축물", "역사유물", "종교유물", "미술품", "보물", "화석", "식물", "곤충"]);
    }

    /// 수태고지 셋: 하나만 읽으면 계속 알리고, 셋 다 읽으면 그만 알린다
    #[test]
    fn asks_until_all_clicked() {
        let (rd, hub) = (Reader::new(), Hub::new("t".into(), || {}));
        let ids = rd.same("수태고지", "미술품");
        assert_eq!(ids.len(), 3);
        hub.same(1, "미술품", "수태고지", true);
        for (k, id) in ids.iter().enumerate() {
            assert_eq!(hub.cat(1, "미술품").2.len(), 1, "{k}개 읽음");
            hub.add(1, *id);
            clear(&hub, &rd, 1, "미술품");
        }
        assert!(hub.cat(1, "미술품").2.is_empty());
        assert_eq!(click("수태고지"), "수태고지는 직접 클릭해 주세요");
        assert_eq!(click("성모의 제관"), "성모의 제관은 직접 클릭해 주세요");
    }

    /// 안내 말과 다음 분류. HUD_OUT 폴더를 주면 그림도 남긴다
    #[test]
    fn guides() {
        let rd = Reader::new();
        let hub = Hub::new("t".into(), || {});
        let (g, mut order) = (load("cats.png"), vec![]);
        let at = rd.unrep(&g).unwrap();
        let mut v = view(&rd, &g);
        v.rows[2] = Some(("역사유물", Some(79)));
        for r in v.rows.iter().flatten() {
            assert!(hub.need(1, r.0, r.1.unwrap()) && !hub.need(1, r.0, r.1.unwrap()));
        }
        learn(&mut order, &v);
        let look = |n: &str, v: &View| {
            let (l, r, k) = panels(&hub, 1, &order, v);
            let (a, c) = (guide::image(&l, 1.0), guide::image(&r, 1.0));
            println!("{n}: 왼쪽 {}x{} 오른쪽 {}x{} 테두리 {k:?}", a.w, a.h, c.w, c.h);
            assert!(a.w < 260 && c.w < 400);
            if let Ok(d) = std::env::var("HUD_OUT") {
                let mut b = g.clone();
                if let Some(p) = k.map(|k| frame(k, at, 1.0)) {
                    let (w, h, t) = p.frame.unwrap();
                    for y in 0..h {
                        for x in (0..w).filter(|x| y < t || y >= h - t || *x < t || *x >= w - t) {
                            let i = ((p.y + y) as usize * b.w + (p.x + x) as usize) * 3;
                            b.data[i..i + 3].copy_from_slice(&guide::FRAME);
                        }
                    }
                }
                let (w, h) = (a.w + b.w + c.w + 16, b.h.max(a.h).max(c.h));
                let mut o = Rgb::new(w, h, vec![70; w * h * 3]);
                for (im, x0) in [(&a, 0), (&b, a.w + 8), (&c, a.w + b.w + 16)] {
                    for y in 0..im.h {
                        o.data[(y * w + x0) * 3..][..im.w * 3].copy_from_slice(&im.data[y * im.w * 3..][..im.w * 3]);
                    }
                }
                recog::pngio::save_rgb(&std::path::Path::new(&d).join(format!("cats-{n}.png")), &o).unwrap();
            }
            (format!("{l:?}"), format!("{r:?}"), k, r.wheel)
        };
        // 아직 아무것도 안 읽음
        let (_, r, k, wh) = look("1-start", &v);
        assert!(k == Some(0) && wh == Some(true) && r.contains("▶ 사적") && !r.contains("인식"));
        // 24개 가운데 22개
        (0..22).for_each(|i| hub.put(1, "사적", i));
        hub.same(1, "사적", "수태고지", true);
        let (l, r, k, _) = look("2-short", &v);
        assert!(k == Some(0) && l.contains("22 / 24") && r.contains("22개만 인식되었어요.") && r.contains("2개가 미인식되었어요.") && r.contains("수태고지는 직접 클릭해 주세요"));
        assert!(format!("{:?}", beside_list(&hub, 1, "사적")).contains("2개가 미인식"));
        // 다 읽음: 다음 분류로
        (22..24).for_each(|i| hub.put(1, "사적", i));
        let (l, r, k, _) = look("3-done", &v);
        assert!(k == Some(1) && l.contains("1/4") && r.contains("24개가 모두 인식되었어요!") && r.contains("▶ 종교건축물"));
        assert!(format!("{:?}", beside_list(&hub, 1, "사적")).contains("모두 인식"));
        // 다음 분류가 화면 위쪽에 가려짐 → 휠을 위로
        let b = View { rows: [v.rows[2], v.rows[3], None, None], pick: None, total: v.total };
        let (_, r, k, wh) = look("4-up", &b);
        assert!(k.is_none() && wh == Some(false) && r.contains("위로"));
        // 보이는 분류는 다 읽었지만 전체 수에 모자람 → 휠을 아래로. 모두 맞으면 끝
        for c in v.rows.iter().flatten() {
            (0..c.1.unwrap()).for_each(|i| hub.put(1, c.0, i));
        }
        let (_, r, k, wh) = look("5-more", &v);
        assert!(k.is_none() && wh == Some(true) && r.contains("다음 분류"));
        let (_, r, _, wh) = look("6-all", &View { total: Some(24 + 14 + 79 + 54), ..v.clone() });
        assert!(wh.is_none() && r.contains("모든 분류가 다"));
        // 다른 창과 섞이지 않고, 다음 캐릭터를 누르면 비운다
        assert_eq!(hub.cat(2, "사적"), (0, None, vec![]));
        hub.next(1);
        assert_eq!(hub.cat(1, "사적"), (0, None, vec![]));
        assert!(beside_list(&hub, 1, "사적").is_none());
    }
}
