//! 화면 맨 왼쪽 위에 배의 키가 있나 = 바다에 있나 (2026-12-28 사용자가 알려 줌. 육지에서는 그 자리에 지명이 나온다).
//! 키가 돌아가고 가운데 돛 단계 숫자가 바뀌어도 그대로인 둥근 테두리 둘만 본다: 갈색 테두리와 바로 안쪽의 어두운 테두리
use recog::Rgb;

/// 게임 화면 왼쪽 위에서 떠야 하는 크기 (배율 100%)
pub const SIZE: i64 = 48;
const MID: i64 = 24;
/// 갈색 테두리와 어두운 테두리의 반지름
const RIM: f64 = 14.7;
const GAP: f64 = 12.3;
const N: usize = 40;

pub fn seen(g: &Rgb) -> bool {
    // 창 테두리나 화면 배율 때문에 두 점까지 비켜날 수 있다
    (-2..=2).any(|dy| (-2..=2).any(|dx| fits(g, MID + dx, MID + dy)))
}

fn fits(g: &Rgb, cx: i64, cy: i64) -> bool {
    let count = |r: f64, ok: fn([u8; 3]) -> bool| {
        (0..N)
            .filter(|&k| {
                let a = k as f64 * std::f64::consts::TAU / N as f64;
                let (x, y) = (cx + (r * a.cos()).round() as i64, cy + (r * a.sin()).round() as i64);
                x >= 0 && y >= 0 && x < g.w as i64 && y < g.h as i64 && ok(g.px(x as usize, y as usize))
            })
            .count()
    };
    let brown = |[r, gr, b]: [u8; 3]| r > 85 && r >= gr && gr >= b.saturating_sub(4) && r > b.saturating_add(18);
    let dark = |[r, gr, b]: [u8; 3]| r < 85 && gr < 75 && b < 100;
    count(RIM, brown) * 10 >= N * 8 && count(GAP, dark) * 10 >= N * 8
}

#[cfg(test)]
mod module_tests {
    use super::*;
    use recog::pngio::load_rgb;

    fn helm() -> Rgb {
        load_rgb(include_bytes!("../tests/helm.png")).unwrap()
    }

    /// (x, y) 자리의 색을 다른 자리에서 가져온다
    fn warp(g: &Rgb, f: impl Fn(f64, f64) -> (f64, f64)) -> Rgb {
        let mut o = Rgb::new(g.w, g.h, vec![120; g.w * g.h * 3]);
        for y in 0..g.h {
            for x in 0..g.w {
                let (u, v) = f(x as f64, y as f64);
                let (u, v) = (u.clamp(0.0, g.w as f64 - 1.001), v.clamp(0.0, g.h as f64 - 1.001));
                let (i, j, a, b) = (u as usize, v as usize, u.fract(), v.fract());
                for c in 0..3 {
                    let p = |x: usize, y: usize| g.data[(y * g.w + x) * 3 + c] as f64;
                    o.data[(y * g.w + x) * 3 + c] = ((p(i, j) * (1.0 - a) + p(i + 1, j) * a) * (1.0 - b) + (p(i, j + 1) * (1.0 - a) + p(i + 1, j + 1) * a) * b) as u8;
                }
            }
        }
        o
    }

    #[test]
    fn helm_turned_moved_and_soft() {
        let g = helm();
        assert!(seen(&g));
        for deg in (0..360).step_by(5) {
            let (s, c) = (deg as f64).to_radians().sin_cos();
            assert!(seen(&warp(&g, |x, y| (24.0 + (x - 24.0) * c - (y - 24.0) * s, 24.0 + (x - 24.0) * s + (y - 24.0) * c))), "{deg}도");
        }
        for (dx, dy) in [(1.0, 0.0), (0.0, 1.0), (-1.0, -1.0), (0.5, 0.5)] {
            assert!(seen(&warp(&g, |x, y| (x + dx, y + dy))), "{dx} {dy}");
        }
        // 가운데 숫자가 달라도
        let mut n = g.clone();
        for y in 16..32 {
            n.data[(y * n.w + 18) * 3..(y * n.w + 30) * 3].fill(255);
        }
        assert!(seen(&n));
    }

    #[test]
    fn not_a_helm() {
        for v in [0, 60, 130, 255] {
            assert!(!seen(&Rgb::new(48, 48, vec![v; 48 * 48 * 3])));
        }
        // HELM_LIST: 캡처 목록 파일. 첫 칸이 1 이면 바다. 왼쪽 위 근처 어디를 떠도 본다
        let Ok(l) = std::env::var("HELM_LIST") else { return };
        let mut n = 0;
        for f in std::fs::read_to_string(l).unwrap().lines() {
            let (sea, f) = f.split_once('|').unwrap();
            let Some(g) = load_rgb(&std::fs::read(f).unwrap()) else {
                println!("못 엶: {f}");
                assert_ne!(sea, "1");
                continue;
            };
            let hit = (0..45).any(|y| (0..12).any(|x| seen(&g.crop(x, y, x + SIZE, y + SIZE))));
            assert_eq!(hit, sea == "1", "{f}");
            n += 1;
        }
        let (g, t) = (helm(), std::time::Instant::now());
        let k = (0..1000).filter(|_| seen(std::hint::black_box(&g))).count();
        println!("캡처 {n}장 · 한 번에 {:?} ({k})", t.elapsed() / 1000);
    }
}
