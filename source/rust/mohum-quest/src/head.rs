//! 화면 맨 위의 제목으로 창을 가린다: 「퀘스트의뢰」 = 보통 알선, 「목적지별의뢰계약」 = 목적지별 알선 (2026-12-28 사용자)
//! 창이 떠 있는 내내 보이므로, 금방 지나가는 확인 창과 달리 놓치지 않는다
use recog::Rgb;
use recog::cv::{Mask, trim_mask};

/// 게임 화면 왼쪽 위에서 제목이 있는 칸
pub const SIZE: (i64, i64) = (280, 40);
/// 제목이 이만큼 비켜나 있어도 된다
const MOVE: i64 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Kind {
    #[default]
    Unknown,
    Plain,
    Dest,
}

pub struct Head {
    /// (종류, 글자, 칸 안의 자리)
    tpl: Vec<(Kind, Mask, (i64, i64))>,
}

fn white(g: &Rgb) -> Mask {
    g.min_channel().gt(200.0)
}

impl Head {
    pub fn new() -> Self {
        let one = |k, png: &[u8], w: i64| {
            // 글자만: 양옆의 장식과 하늘색 띠는 뺀다
            let m = white(&recog::pngio::load_rgb(png).unwrap()).crop(38, 8, 38 + w, 34);
            let on = |x: i64, y: i64| m.data[y as usize * m.w + x as usize];
            let x = (0..m.w as i64).find(|&x| (0..m.h as i64).any(|y| on(x, y))).unwrap();
            let y = (0..m.h as i64).find(|&y| (0..m.w as i64).any(|x| on(x, y))).unwrap();
            (k, trim_mask(&m).unwrap(), (38 + x, 8 + y))
        };
        Head { tpl: vec![one(Kind::Plain, include_bytes!("head0.png"), 122), one(Kind::Dest, include_bytes!("head1.png"), 194)] }
    }

    /// g = 게임 화면 왼쪽 위 SIZE 칸
    pub fn read(&self, g: &Rgb) -> Kind {
        let m = white(g);
        let score = |t: &Mask, (x, y): (i64, i64)| {
            if x < 0 || y < 0 || x as usize + t.w > m.w || y as usize + t.h > m.h {
                return 1.0;
            }
            let on = t.data.iter().filter(|v| **v).count();
            let miss: usize = (0..t.h).map(|r| t.data[r * t.w..][..t.w].iter().zip(&m.data[(y as usize + r) * m.w + x as usize..]).filter(|(a, b)| a != b).count()).sum();
            miss as f64 / on as f64
        };
        let best = |t: &(Kind, Mask, (i64, i64))| {
            let l = (-MOVE..=MOVE).flat_map(|dy| (-MOVE..=MOVE).map(move |dx| (dx, dy)));
            (l.map(|(dx, dy)| score(&t.1, (t.2.0 + dx, t.2.1 + dy))).fold(1.0, f64::min), t.0)
        };
        self.tpl.iter().map(best).min_by(|a, b| a.0.total_cmp(&b.0)).filter(|b| b.0 < 0.35).map_or(Kind::Unknown, |b| b.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recog::pngio::load_rgb;

    #[test]
    fn tells_the_two_windows_apart() {
        let h = Head::new();
        for (k, b) in [(Kind::Plain, &include_bytes!("head0.png")[..]), (Kind::Dest, &include_bytes!("head1.png")[..])] {
            let g = load_rgb(b).unwrap();
            assert_eq!(h.read(&g), k);
            // 자리가 밀리거나, 화면 배율 때문에 조금 뭉개져도 안다
            for (dx, dy) in [(-3i64, -2i64), (4, 3)] {
                let mut p = Rgb::new(g.w, g.h, vec![90; g.data.len()]);
                for y in 0..g.h as i64 {
                    for x in 0..g.w as i64 {
                        let (a, b) = (x + dx, y + dy);
                        if a >= 0 && b >= 0 && a < g.w as i64 && b < g.h as i64 {
                            let o = (b as usize * g.w + a as usize) * 3;
                            p.data[o..o + 3].copy_from_slice(&g.px(x as usize, y as usize));
                        }
                    }
                }
                assert_eq!(h.read(&p), k, "{dx},{dy}");
            }
            let mut soft = g.clone();
            for i in 3..soft.data.len() - 3 {
                soft.data[i] = ((g.data[i - 3] as u32 + g.data[i] as u32 * 6 + g.data[i + 3] as u32) / 8) as u8;
            }
            assert_eq!(h.read(&soft), k);
        }
        for v in [0, 90, 255] {
            assert_eq!(h.read(&Rgb::new(280, 40, vec![v; 280 * 40 * 3])), Kind::Unknown);
        }
        assert_eq!(h.read(&Rgb::new(100, 20, vec![0; 6000])), Kind::Unknown);
    }
}
