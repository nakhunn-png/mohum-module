//! 어느 칸으로 뽑은 목록인지 판단한다. 잘못 적느니 적지 않는다.
//! 확인 창에서 칸 이름을 봄 → (지도가 사라지고) 퀘스트 창이 열림 → 그 목록의 퀘스트는 그 칸의 것
use std::collections::HashMap;

/// 확인 창이 사라진 뒤 퀘스트 창이 열릴 때까지 기다리는 시간(초)
const WAIT: f64 = 30.0;

#[derive(Default)]
pub struct Track {
    armed: Option<(usize, f64)>,
    batch: Option<Batch>,
}

struct Batch {
    of: usize,
    seen: HashMap<usize, String>,
    /// 창을 닫았다 다시 열면, 아는 번호의 퀘스트가 그대로인 것을 볼 때까지 믿지 않는다
    sure: bool,
}

#[derive(Debug, PartialEq)]
pub enum Got {
    /// 처음 본 것: (칸, 이 목록에서 몇 개째)
    New(usize, usize),
    /// 이미 적은 것
    Old(usize, usize),
    /// 어느 칸으로 뽑은 것인지 모름
    Unknown,
}

impl Track {
    /// 확인 창이 보임
    pub fn dialog(&mut self, of: usize, t: f64) {
        self.armed = Some((of, t));
    }

    /// 확인 창은 닫혔는데 지도가 그대로다 = 「아니오」
    pub fn refused(&mut self) {
        self.armed = None;
    }

    /// 「의뢰 없음」 등으로 퀘스트 창이 열리지 않은 채 오래 지났으면 고른 칸을 잊는다
    pub fn tick(&mut self, t: f64) {
        if self.armed.is_some_and(|a| t - a.1 > WAIT) {
            self.armed = None;
        }
    }

    /// 칸을 아는 목록이 있거나 곧 열릴 것임
    pub fn busy(&self) -> bool {
        self.armed.is_some() || self.batch.is_some()
    }

    pub fn armed(&self) -> bool {
        self.armed.is_some()
    }

    /// 이미 받은 퀘스트를 보고 있음. 어느 목록에나 있으므로 목록을 가리는 데 쓰지 않고, 고른 칸만 잊지 않게 한다
    pub fn taken(&mut self, t: f64) {
        if let Some(a) = self.armed.as_mut().filter(|a| t - a.1 <= WAIT) {
            a.1 = t;
        }
    }

    /// 보통 알선의 목록이 떠 있음: 고른 칸도 앞의 목록도 잊는다
    pub fn forget(&mut self) {
        (self.armed, self.batch) = (None, None);
    }

    /// 화면에 보여 줄 칸과 읽은 퀘스트들 (번호 순)
    pub fn now(&self) -> (Option<usize>, Vec<(usize, String)>) {
        if let Some((of, _)) = self.armed {
            return (Some(of), vec![]);
        }
        let Some(b) = &self.batch else { return (None, vec![]) };
        let mut v: Vec<_> = b.seen.iter().map(|(n, s)| (*n, s.clone())).collect();
        v.sort();
        (Some(b.of), v)
    }

    /// 퀘스트 창이 닫힘
    pub fn closed(&mut self) {
        if let Some(b) = &mut self.batch {
            b.sure = false;
        }
    }

    /// 퀘스트 창에서 no 번째 퀘스트를 봄
    pub fn quest(&mut self, no: usize, name: &str, t: f64) -> Got {
        let same = self.batch.as_ref().and_then(|b| b.seen.get(&no)).map(|n| n == name);
        if let Some((of, at)) = self.armed.take() {
            // 앞서 뽑은 목록이 그대로 떠 있으면 새로 뽑은 것이 아니다
            if t - at <= WAIT && same != Some(true) {
                self.batch = Some(Batch { of, seen: HashMap::from([(no, name.to_string())]), sure: true });
                return Got::New(of, 1);
            }
        }
        match same {
            // 같은 번호의 퀘스트가 바뀌었다 = 보통 알선서를 써서 목록이 바뀜
            Some(false) => {
                self.batch = None;
                Got::Unknown
            }
            Some(true) => {
                let b = self.batch.as_mut().unwrap();
                b.sure = true;
                Got::Old(b.of, b.seen.len())
            }
            None => match &mut self.batch {
                Some(b) if b.sure => {
                    b.seen.insert(no, name.to_string());
                    Got::New(b.of, b.seen.len())
                }
                _ => Got::Unknown,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_normal_run() {
        let mut t = Track::default();
        assert_eq!(t.quest(1, "가", 0.0), Got::Unknown); // 알선서를 쓰기 전의 목록
        t.dialog(12, 1.0);
        assert_eq!(t.quest(1, "나", 3.0), Got::New(12, 1));
        assert_eq!(t.quest(2, "다", 4.0), Got::New(12, 2));
        assert_eq!(t.quest(1, "나", 5.0), Got::Old(12, 2));
        t.dialog(3, 6.0);
        assert_eq!(t.quest(1, "라", 8.0), Got::New(3, 1));
    }

    #[test]
    fn saying_no_keeps_the_old_list() {
        let mut t = Track::default();
        t.dialog(12, 1.0);
        t.quest(1, "나", 2.0);
        t.dialog(3, 3.0);
        t.refused();
        t.closed();
        assert_eq!(t.quest(2, "다", 5.0), Got::Unknown); // 아직 같은 목록인지 모른다
        assert_eq!(t.quest(1, "나", 6.0), Got::Old(12, 1));
        assert_eq!(t.quest(2, "다", 7.0), Got::New(12, 2));
        // 「아니오」를 못 알아챘어도 같은 목록이면 새 칸으로 적지 않는다
        t.dialog(3, 8.0);
        assert_eq!(t.quest(1, "나", 9.0), Got::Old(12, 2));
    }

    #[test]
    fn a_plain_dispatch_ends_it() {
        let mut t = Track::default();
        t.dialog(12, 1.0);
        t.quest(1, "나", 2.0);
        assert_eq!(t.quest(1, "마", 3.0), Got::Unknown);
        assert_eq!(t.quest(2, "바", 4.0), Got::Unknown);
    }

    /// 받은 퀘스트가 1번에 늘 있어도 다음 칸의 목록을 앞 칸의 것으로 적지 않는다
    #[test]
    fn a_taken_quest_is_left_out() {
        let mut t = Track::default();
        t.dialog(2, 1.0);
        t.taken(2.0);
        assert_eq!(t.quest(2, "나", 3.0), Got::New(2, 1));
        t.closed();
        t.dialog(10, 10.0);
        t.taken(12.0);
        t.taken(39.0);
        t.tick(45.0); // 오래 보고 있어도 고른 칸을 잊지 않는다
        assert_eq!(t.quest(3, "다", 46.0), Got::New(10, 1));
        assert_eq!(t.now().1, [(3, "다".to_string())]);
    }

    #[test]
    fn too_late() {
        let mut t = Track::default();
        t.dialog(12, 1.0);
        t.tick(20.0);
        assert!(t.armed());
        t.tick(40.0);
        assert!(!t.armed());
        t.dialog(12, 50.0);
        assert_eq!(t.quest(1, "나", 100.0), Got::Unknown);
    }
}
