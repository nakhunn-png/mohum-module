//! 게임 화면 읽기: 측량 좌표·나침반·뱃머리 (감지기 collector.rs 의 네비 부분과 같은 방법).
//!
//! 렉을 줄이려고 화면 전체가 아니라 오른쪽 아래 구석(320×380)만 복사한다. 전체를 받는 때는 도시 이름을 한 번 읽을 때뿐이다
//! (켠 직후와 좌표가 끊긴 직후. 지도 항해일지가 입항한 도시로 바로 마감하게). 도시를 읽었거나 TOWN_SEC 가 지나면 다시 구석만.
use crate::nav::NavHub;
use capture::{Hwnd, WindowCapture};
use recog::ally::AllyReader;
use recog::recognizer::CITY_BOX;
use recog::{Recognizer, Rgb};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const IDLE_MS: u64 = 2500; // 측량 좌표가 안 보일 때
const NAV_MS: u64 = 100; // 보일 때 (1초에 10번)
const NAV_LOW_MS: u64 = 250; // 트레이 '렉 줄이기' (1초에 4번)
const MISS_MS: u64 = 500; // 좌표가 막 끊겼을 때 (입항인지 확인)
const MISS_SEC: f64 = 1.0; // 이만큼 안 보이면 전체 화면으로 도시를 읽어 본다
const LOST_SEC: f64 = 5.0; // 이만큼 안 보이면 측량을 끈 것으로 보고 배를 지운다
const TOWN_SEC: f64 = 60.0; // 도시 이름을 찾아보는 시간
const HD_STEP: f64 = 0.5; // 방향이 이만큼 바뀌면 보낸다
const HD_JUMP: f64 = 20.0; // 한 장면만 이보다 크게 튀면 버린다
const RESEND_SEC: f64 = 5.0; // 그대로여도 이 간격으로 보낸다

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// a - b 를 -180~180 으로
fn ang_diff(a: f64, b: f64) -> f64 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

fn moved(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => ang_diff(a, b).abs() >= HD_STEP,
        (None, None) => false,
        _ => true,
    }
}

/// 도시 표. 스캐너 exe 는 크기를 줄이려고 눌러 담은 것을 푼다 (mohum-scan/build.rs)
#[allow(unexpected_cfgs)]
fn table() -> &'static str {
    #[cfg(packed)]
    return crate::pack::cities();
    #[cfg(not(packed))]
    include_str!("../../../web/data/cities.json")
}

fn city_names() -> Vec<String> {
    let v: serde_json::Value = serde_json::from_str(table()).expect("도시 목록");
    v["cities"].as_array().expect("도시 목록").iter().filter_map(|c| c["name"].as_str().map(String::from)).collect()
}

struct Win {
    cap: WindowCapture,
    /// 마지막으로 본 화면의 시각
    at: f64,
    /// 마지막으로 좌표를 읽은 때 (0 = 측량이 꺼져 있음)
    t_nav: f64,
    t_sent: f64,
    xy: Option<(u32, u32)>,
    hd: Option<f64>,
    bw: Option<f64>,
    hd_raw: Option<f64>,
    /// 이때까지 도시 이름을 찾아본다 (0 = 안 찾음)
    town_until: f64,
}

impl Win {
    fn new(h: Hwnd) -> Self {
        Win { cap: WindowCapture::new(h, IDLE_MS), at: 0.0, t_nav: 0.0, t_sent: 0.0, xy: None, hd: None, bw: None, hd_raw: None, town_until: now() + TOWN_SEC }
    }

    /// 다음 장을 어떻게 받을지 정한다
    fn plan(&self, t: f64, low: bool) {
        let miss = self.t_nav > 0.0 && t - self.t_nav > MISS_SEC;
        let ms = match (self.t_nav > 0.0, miss, low) {
            (false, _, _) => IDLE_MS,
            (_, true, _) => MISS_MS,
            (_, _, true) => NAV_LOW_MS,
            _ => NAV_MS,
        };
        self.cap.set_interval(ms);
        self.cap.set_part(t >= self.town_until || (self.t_nav > 0.0 && !miss));
    }
}

pub struct Reader {
    hub: Arc<NavHub>,
    low: Arc<AtomicBool>,
    /// 지금 읽을 게임 창들
    find: Box<dyn Fn() -> Vec<Hwnd> + Send>,
    wins: HashMap<Hwnd, Win>,
    r: Recognizer,
    ally: AllyReader,
}

impl Reader {
    pub fn new(hub: Arc<NavHub>, low: Arc<AtomicBool>, find: impl Fn() -> Vec<Hwnd> + Send + 'static) -> Self {
        Reader { hub, low, find: Box::new(find), wins: HashMap::new(), r: Recognizer::new::<String>(&[], &city_names(), None), ally: AllyReader::new() }
    }

    pub fn run(mut self) {
        let mut t_scan = 0.0;
        loop {
            if now() - t_scan > 3.0 {
                self.refresh();
                t_scan = now();
            }
            for h in self.wins.keys().copied().collect::<Vec<_>>() {
                self.step(h);
            }
            let fast = self.wins.values().any(|w| w.t_nav > 0.0);
            std::thread::sleep(Duration::from_millis(if fast { 20 } else { 100 }));
        }
    }

    fn refresh(&mut self) {
        let hw = (self.find)();
        let hub = &self.hub;
        self.wins.retain(|h, w| {
            let live = hw.contains(h) && !w.cap.closed();
            if !live {
                w.cap.stop();
                hub.drop_ship(*h);
                hub.drop_town(*h);
            }
            live
        });
        for h in hw {
            self.wins.entry(h).or_insert_with(|| Win::new(h));
        }
    }

    fn step(&mut self, h: Hwnd) {
        let Some(w) = self.wins.get_mut(&h) else { return };
        let t = now();
        // 화면이 안 와도(최소화 등) 오래 안 보인 배는 지운다
        if w.t_nav > 0.0 && t - w.t_nav > LOST_SEC {
            (w.t_nav, w.xy, w.hd, w.bw, w.hd_raw) = (0.0, None, None, None, None);
            self.hub.drop_ship(h);
        }
        let Some(f) = w.cap.latest().filter(|f| f.at != w.at && t - f.at <= 5.0 && !capture::is_minimized(h)) else {
            w.plan(t, self.low.load(Ordering::SeqCst));
            return;
        };
        w.at = f.at;
        let off = if f.part { (0, 0) } else { w.cap.client_offset() };
        if let Some(c) = recog::nav::read_coords(&f.rgb, off) {
            w.town_until = 0.0; // 바다
            let (mut hd, bw) = (recog::nav::read_heading(&f.rgb, off), recog::nav::read_bow(&f.rgb, off));
            // 나침반이 한 장면만 크게 튀면 직전 값을 쓰고, 다음 장면도 그 근처면 받아들인다
            if let Some(r0) = std::mem::replace(&mut w.hd_raw, hd) {
                if hd.is_none_or(|v| ang_diff(v, r0).abs() > HD_JUMP) {
                    hd = w.hd;
                }
            }
            w.t_nav = t;
            if Some(c) != w.xy || moved(hd, w.hd) || moved(bw, w.bw) || t - w.t_sent > RESEND_SEC {
                (w.xy, w.hd, w.bw, w.t_sent) = (Some(c), hd, bw, t);
                self.hub.update(h, "", c.0, c.1, t, hd, bw);
            }
        } else {
            if w.t_nav > 0.0 && w.town_until == 0.0 && t - w.t_nav > MISS_SEC {
                w.town_until = t + TOWN_SEC; // 좌표가 끊김: 입항했는지 본다
            }
            if !f.part && t < w.town_until {
                if let Some(city) = read_town(&mut self.r, &mut self.ally, &f.rgb, off) {
                    self.hub.set_town(h, "", &city, t);
                    w.town_until = 0.0;
                }
            }
        }
        w.plan(t, self.low.load(Ordering::SeqCst));
    }
}

/// 왼쪽 위 도시 이름 ('카사블랑카 (동맹국 🚩)' 는 괄호 앞까지). 도시 목록에 있는 이름만
fn read_town(r: &mut Recognizer, ally: &mut AllyReader, rgb: &Rgb, off: (i64, i64)) -> Option<String> {
    ally.set_extra(r.spacing());
    let b = CITY_BOX;
    let cut = ally.read_town(&rgb.crop(off.0 + b.0, off.1 + b.1, off.0 + b.2, off.1 + b.3)).map(|v| v.2);
    let (name, conf) = r.read_city_upto(rgb, off, cut);
    r.log.clear();
    ally.log.clear();
    name.filter(|n| conf >= 0.6 && !n.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angles() {
        assert_eq!(ang_diff(359.0, 1.0), -2.0);
        assert_eq!(ang_diff(1.0, 359.0), 2.0);
        assert!(moved(Some(0.0), Some(359.0)) && !moved(Some(10.2), Some(10.0)) && moved(None, Some(1.0)));
    }

    #[test]
    fn town_from_screens() {
        let mut r = Recognizer::new::<String>(&[], &city_names(), None);
        let mut a = AllyReader::new();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../collector/tests/fixtures");
        let mut load = |f: &str| {
            let g = recog::pngio::load_rgb(&std::fs::read(dir.join(f)).unwrap()).unwrap();
            (read_town(&mut r, &mut a, &g, (2, 39)), recog::nav::read_coords(&g, (2, 39)))
        };
        assert_eq!(load("home.png"), (Some("샌프란시스코".into()), None));
        assert_eq!(load("market_glass.png"), (None, None)); // 교역 창이 열려 지명이 안 보임
    }
}
