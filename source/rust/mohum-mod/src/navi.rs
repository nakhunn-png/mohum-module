//! 바다의 배 위치는 Navigator 가 읽은 것을 받는다 (2027-01-02 사용자: 시세 모듈 1.5.5 와 같은 방법).
//! services/link.js 가 `navi` 로 보낸다. 그동안 그 창은 좌표를 읽으려고 화면을 복사하지 않는다.
//! 좌표가 끊기면(입항·측량 끔·Navigator 가 못 읽음) 전처럼 mohum-nav 의 읽기가 직접 본다. 스캐너 exe 와 네비 exe 는 예전 방법 그대로다.
use crate::log;
use crate::nav::NavHub;
use capture::Hwnd;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 이만큼 소식이 없으면 끊긴 것 (link.js 는 그대로여도 1초마다 보낸다)
const QUIET_SEC: f64 = 3.0;
/// 끊긴 뒤 이만큼 지나도 직접 읽은 좌표가 없으면 배를 지운다 (mohum-nav 의 LOST_SEC 와 같음)
const LOST_SEC: f64 = 5.0;
/// 그대로여도 이 간격으로 지도에 보낸다
const RESEND_SEC: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fix {
    x: u32,
    y: u32,
    hd: Option<f64>,
    at: f64,
}

/// `{kind:"navi", x, y, hd}`. 좌표가 없거나 지도 밖이면 None (= 지금 못 읽음)
fn parse(v: &Value, at: f64) -> Option<Fix> {
    let n = |k: &str, max: f64| v[k].as_f64().map(f64::round).filter(|n| (0.0..max).contains(n));
    Some(Fix { x: n("x", 16384.0)? as u32, y: n("y", 8192.0)? as u32, hd: v["hd"].as_f64().filter(|d| d.is_finite()).map(|d| d.rem_euclid(360.0)), at })
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// 지도에 마지막으로 보낸 것
#[derive(Clone, Copy)]
struct Sent {
    h: Hwnd,
    fix: Fix,
    /// 보낸 시각
    at: f64,
}

#[derive(Default)]
struct In {
    fix: Option<Fix>,
    /// 측량을 읽는 게임 창. Navigator 의 좌표는 이 창의 것이다
    survey: Option<Hwnd>,
    sent: Option<Sent>,
    used: bool,
}

pub struct Navi {
    hub: Arc<NavHub>,
    m: Mutex<In>,
}

impl Navi {
    pub fn new(hub: Arc<NavHub>) -> Arc<Self> {
        Arc::new(Navi { hub, m: Default::default() })
    }

    pub fn put(&self, v: &Value) {
        self.m.lock().unwrap().fix = parse(v, now());
    }

    pub fn survey(&self, h: Option<Hwnd>) {
        self.m.lock().unwrap().survey = h;
    }

    /// 직접 읽을 창: Navigator 가 읽어 주는 창은 뺀다
    pub fn rest(&self, wins: Vec<Hwnd>) -> Vec<Hwnd> {
        let skip = self.m.lock().unwrap().live(now());
        wins.into_iter().filter(|h| skip.is_none_or(|s| s.0 != *h)).collect()
    }

    /// wins = 이 모듈이 배 위치를 읽을 창들. 비어 있으면(네비를 껐거나 다른 네비가 읽음) 쉰다
    pub fn run(&self, wins: impl Fn() -> Vec<Hwnd>) {
        loop {
            self.step(&wins(), now());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn step(&self, wins: &[Hwnd], t: f64) {
        let mut g = self.m.lock().unwrap();
        let live = g.live(t).filter(|l| wins.contains(&l.0));
        if live.is_some() != g.used {
            g.used = live.is_some();
            log(if g.used { "[네비] Navigator 가 읽은 좌표를 씁니다 · 좌표를 읽으려고 화면을 복사하지 않습니다" } else { "[네비] Navigator 좌표가 없음 · 직접 읽습니다" });
        }
        // 창이 바뀌었거나 이제 읽지 않는 창이면 바로 지운다. 끊긴 것이면 직접 읽기가 이어받을 때까지 둔다
        if let Some(s) = g.sent {
            let gone = !wins.contains(&s.h) || live.is_some_and(|l| l.0 != s.h);
            if gone || (live.is_none() && t - s.fix.at > LOST_SEC) {
                if self.hub.at(s.h) == Some(s.at) {
                    self.hub.drop_ship(s.h);
                }
                g.sent = None;
            }
        }
        let Some((h, fix)) = live else { return };
        // 직접 읽기가 멈추면서 배를 지웠거나 그쪽이 보낸 것이 남아 있으면 다시 보낸다
        let same = g.sent.is_some_and(|s| s.h == h && (s.fix.x, s.fix.y, s.fix.hd) == (fix.x, fix.y, fix.hd) && t - s.at <= RESEND_SEC && self.hub.at(h) == Some(s.at));
        if !same {
            self.hub.update(h, "", fix.x, fix.y, t, fix.hd, None);
            g.sent = Some(Sent { h, fix, at: t });
        } else if let Some(s) = g.sent.as_mut() {
            s.fix.at = fix.at;
        }
    }
}

impl In {
    fn live(&self, t: f64) -> Option<(Hwnd, Fix)> {
        Some((self.survey?, self.fix.filter(|f| t - f.at <= QUIET_SEC)?))
    }
}

#[cfg(test)]
mod module_tests {
    use super::*;
    use serde_json::json;

    fn set(n: &Navi, x: u32, at: f64) {
        n.m.lock().unwrap().fix = Some(Fix { x, y: 9, hd: Some(90.0), at });
    }

    #[test]
    fn reads_navigator_position() {
        assert_eq!(parse(&json!({ "x": 16031.6, "y": 3216.2, "hd": -10.0 }), 5.0), Some(Fix { x: 16032, y: 3216, hd: Some(350.0), at: 5.0 }));
        assert_eq!(parse(&json!({ "x": 1, "y": 2, "hd": null }), 0.0).unwrap().hd, None); // 방향을 못 읽어도 좌표는 쓴다
        for v in [json!({ "kind": "navi" }), json!({ "x": null, "y": 2 }), json!({ "x": 20000, "y": 2 }), json!({ "x": 1, "y": -5 }), json!({ "x": "1", "y": 2 })] {
            assert_eq!(parse(&v, 0.0), None, "{v}");
        }
    }

    /// 받은 좌표를 지도로. 그동안 그 창만 직접 읽지 않는다
    #[test]
    fn sends_and_rests_that_window() {
        let hub = Arc::new(NavHub::default());
        let n = Navi::new(hub.clone());
        set(&n, 100, now());
        assert!(n.rest(vec![7, 8]) == [7, 8]); // 어느 창의 것인지 모르면 쓰지 않는다
        n.step(&[7, 8], now());
        assert!(hub.ship().is_none());
        n.survey(Some(7));
        assert!(n.rest(vec![7, 8]) == [8]);
        n.step(&[7, 8], now());
        let v = hub.ship().unwrap();
        assert!(v["id"] == 7 && v["x"] == 100 && v["y"] == 9 && v["hd"] == 90.0 && v["bw"].is_null(), "{v}");
        // 직접 읽기가 멈추면서 지워도 바로 되살린다
        hub.drop_ship(7);
        n.step(&[7, 8], now());
        assert!(hub.at_sea(7));
        // 네비를 끄면 바로 지우고 보내지 않는다
        n.step(&[], now());
        assert!(hub.ship().is_none());
    }

    /// 끊기면 직접 읽는 창으로 돌아가고, 5초 안에 이어 읽지 못하면 배를 지운다
    #[test]
    fn hands_over_when_lost() {
        let hub = Arc::new(NavHub::default());
        let n = Navi::new(hub.clone());
        n.survey(Some(7));
        set(&n, 100, 1000.0);
        n.step(&[7], 1000.0);
        n.put(&json!({ "kind": "navi" }));
        assert!(n.rest(vec![7]) == [7]);
        n.step(&[7], 1004.0);
        assert!(hub.at_sea(7));
        n.step(&[7], 1005.5);
        assert!(!hub.at_sea(7));
        // 그사이 직접 읽은 배는 지우지 않는다
        set(&n, 100, 2000.0);
        n.step(&[7], 2000.0);
        n.put(&json!({ "kind": "navi" }));
        hub.update(7, "", 101, 9, 2004.0, None, None);
        n.step(&[7], 2006.0);
        assert!(hub.at(7) == Some(2004.0));
        // 측량 창이 바뀌면 앞 배는 지운다
        set(&n, 100, 3000.0);
        n.step(&[7, 8], 3000.0);
        n.survey(Some(8));
        n.step(&[7, 8], 3000.1);
        assert!(!hub.at_sea(7) && hub.at_sea(8));
    }
}
