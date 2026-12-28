//! 지역을 고르는 지도가 떠 있는지 본다. 지도에 그려진 나침반·바다 괴물·배 그림 가운데 둘이 제자리에 있으면 지도다
//! (고른 칸은 파랗게 덮이므로 하나는 가려져도 된다)
use recog::Rgb;

const PICS: [(&[u8], (i64, i64)); 3] = [
    (include_bytes!("map0.png"), (75, 240)),
    (include_bytes!("map1.png"), (252, 75)),
    (include_bytes!("map2.png"), (608, 140)),
];

/// 못 찾은 뒤 화면 전체를 다시 찾을 때까지(초). 게임이 느려지지 않게
const REST: f64 = 0.25;

struct Pic {
    w: usize,
    h: usize,
    /// 지도 왼쪽 위에서 이 그림까지
    at: (i64, i64),
    /// (x, y, 색). 눈에 띄는 점부터 두어 다른 곳은 처음 한두 점에서 걸러진다
    dots: Vec<(usize, usize, [u8; 3])>,
}

pub struct Map {
    pics: Vec<Pic>,
    /// 앞서 찾은 자리
    at: Option<(i64, i64)>,
    next: f64,
}

fn off(a: &[u8; 3], b: &[u8]) -> u32 {
    (0..3).map(|c| a[c].abs_diff(b[c]) as u32).sum()
}

impl Pic {
    fn new(png: &[u8], at: (i64, i64)) -> Self {
        let p: Rgb = recog::pngio::load_rgb(png).unwrap();
        let n = p.w * p.h;
        let dot = |i: usize| (i % p.w, i / p.w, [p.data[i * 3], p.data[i * 3 + 1], p.data[i * 3 + 2]]);
        let mean: [u8; 3] = std::array::from_fn(|c| (p.data.iter().skip(c).step_by(3).map(|v| *v as usize).sum::<usize>() / n) as u8);
        let mut dots: Vec<_> = (0..n).map(|k| dot(k * 397 % n)).collect(); // 그림 여기저기가 섞이게 (397 은 36×36 과 서로소)
        dots.sort_by_key(|d| std::cmp::Reverse(off(&d.2, &mean) / 40));
        Pic { w: p.w, h: p.h, at, dots }
    }

    /// 이 그림이 (x, y) 에 있나
    fn fits(&self, g: &Rgb, x: i64, y: i64) -> bool {
        if x < 0 || y < 0 || x as usize + self.w > g.w || y as usize + self.h > g.h {
            return false;
        }
        let (x, y) = (x as usize, y as usize);
        let (mut sum, mut far) = (0u32, 0u32);
        for (k, (dx, dy, c)) in self.dots.iter().enumerate() {
            let o = ((y + dy) * g.w + x + dx) * 3;
            let d = off(c, &g.data[o..o + 3]);
            sum += d;
            far += (d > 150) as u32;
            if (k < 24 && far > 1) || (k >= 8 && sum > 60 * (k as u32 + 1)) {
                return false;
            }
        }
        true
    }
}

impl Map {
    pub fn new() -> Self {
        Map { pics: PICS.iter().map(|(b, at)| Pic::new(b, *at)).collect(), at: None, next: f64::MIN }
    }

    /// 지도의 왼쪽 위가 (x, y) 일 때 제자리에 있는 그림이 둘 이상인가
    fn here(&self, g: &Rgb, (x, y): (i64, i64)) -> bool {
        self.pics.iter().filter(|p| p.fits(g, x + p.at.0, y + p.at.1)).count() >= 2
    }

    /// t: 지금 시각(초)
    pub fn seen(&mut self, g: &Rgb, t: f64) -> bool {
        if self.at.is_some_and(|a| self.here(g, a)) {
            return true;
        }
        if t < self.next {
            return false;
        }
        self.next = t + REST;
        // 그림 둘 가운데 하나는 반드시 보이므로 앞의 두 그림만 찾는다
        for p in &self.pics[..2] {
            for y in 0..=g.h as i64 - p.h as i64 {
                for x in 0..=g.w as i64 - p.w as i64 {
                    let at = (x - p.at.0, y - p.at.1);
                    if p.fits(g, x, y) && self.here(g, at) {
                        self.at = Some(at);
                        return true;
                    }
                }
            }
        }
        false
    }
}
