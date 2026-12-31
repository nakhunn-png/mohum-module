//! 캐릭터별 기록 (2026-12-27 사용자): 몇 번 캐릭터에 등록할지와 이름을 패널에서 정하고, 읽은 것을 이 PC 에 저장해 둔다.
//! 모험웹이 이어지면 아직 등록하지 않은 것(pv·pa·이름)을 `/found` 의 reg 로 주고, 웹이 저장한 뒤 `/sync` 로 지금 도감을 알려 오면 비운다.
//! 그래서 읽을 때 웹이 닫혀 있어도, 그 사이에 Navigator 를 껐다 켜도 등록된다.
use crate::link::Hub;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const N: usize = 4;

#[derive(Default)]
struct Char {
    name: String,
    /// 패널에서 이름을 바꿨고 웹은 아직 모른다
    named: bool,
    /// 발견물 번호, 해역·육지마다 한 글자 (atlas.tsv 의 P 차례. . 못 봄, 0 조사 전, 1 조사 중, 2 완료)
    v: BTreeSet<u32>,
    a: Vec<u8>,
    /// 그중 웹에 아직 등록하지 않은 것
    pv: BTreeSet<u32>,
    pa: Vec<u8>,
    /// 메모리얼: 앨범 번호 → 모은 물건의 열쇠와, 그중 웹에 아직 등록하지 않은 것 (모험웹 me().mm 과 같은 열쇠)
    m: Memo,
    pm: Memo,
}

type Memo = BTreeMap<u32, BTreeSet<String>>;

fn memo_of(v: &Value) -> Memo {
    v.as_object().into_iter().flatten().take(1000).filter_map(|(k, l)| {
        Some((k.parse().ok()?, l.as_array()?.iter().take(100).filter_map(|x| x.as_str()).map(String::from).collect()))
    }).collect()
}

fn memo_json(m: &Memo) -> Value {
    Value::Object(m.iter().map(|(k, l)| (k.to_string(), json!(l))).collect())
}

/// 등록할 캐릭터, 발견물을 함께 등록할 캐릭터들
type Who = (usize, Vec<usize>);

#[derive(Default)]
struct State {
    c: [Char; N],
    /// 지난번에 고른 것
    last: Who,
    /// 웹에서 링크해 둔 캐릭터
    lk: [bool; N],
    /// 게임 창마다 고른 것. 0 = 아직 읽은 창이 없을 때 고른 것 (처음 읽는 창이 가져간다)
    who: HashMap<u32, Who>,
    /// 다시 묻기 전에 창마다 고른 것: 같은 캐릭터를 또 고르면 읽던 데서 이어 간다
    prev: HashMap<u32, Who>,
    /// 고르기 전에 읽은 (발견물, 창)
    hold: Vec<(u32, u32)>,
    /// hub 의 found 를 어디까지 봤나, 창마다 본 월드 아틀라스 (차례, 값)
    from: usize,
    wa: HashMap<u32, (u32, String)>,
    /// 창마다 본 메모리얼 (차례, 값)
    wm: HashMap<u32, (u32, Memo)>,
    /// 모험웹과 한 번이라도 이어졌나. 처음에는 패널의 단추로 열어야 브라우저가 자리를 기억한다
    met: bool,
    /// 고른 때와 바뀐 횟수
    at: u64,
    seq: u64,
    dirty: bool,
    saved: Option<Instant>,
}

pub struct Book {
    file: PathBuf,
    m: Mutex<State>,
}

/// 번호 4개씩 묶어 한 글자 (모험웹 app.js 의 bitsOf 와 같다)
fn hex(l: &BTreeSet<u32>) -> String {
    let mut v = vec![0u8; l.last().map_or(0, |n| *n as usize / 4 + 1)];
    for i in l {
        v[*i as usize / 4] |= 1 << (i % 4);
    }
    v.iter().map(|n| char::from_digit(*n as u32, 16).unwrap()).collect()
}

fn unhex(v: &Value) -> BTreeSet<u32> {
    let d = |(k, c): (usize, char)| {
        let n = c.to_digit(16).unwrap_or(0);
        (0..4).filter(move |b| n >> b & 1 == 1).map(move |b| k as u32 * 4 + b)
    };
    v.as_str().unwrap_or("").chars().take(4096).enumerate().flat_map(d).collect()
}

fn marks(v: &Value) -> Vec<u8> {
    v.as_str().unwrap_or("").bytes().take(4096).map(|c| if matches!(c, b'0'..=b'2') { c } else { b'.' }).collect()
}

fn text(a: &[u8]) -> String {
    String::from_utf8_lossy(a).into_owned()
}

fn set(a: &mut Vec<u8>, k: usize, c: u8) {
    if a.len() <= k {
        a.resize(k + 1, b'.');
    }
    a[k] = c;
}

fn clip(s: &str) -> String {
    s.trim().chars().filter(|c| !c.is_control()).take(12).collect()
}

fn ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn who_of(v: &Value) -> Who {
    let i = v["i"].as_u64().map_or(0, |i| (i as usize).min(N - 1));
    let to: BTreeSet<usize> = v["to"].as_array().into_iter().flatten().filter_map(|x| x.as_u64()).map(|x| x as usize).filter(|x| *x < N && *x != i).collect();
    (i, to.into_iter().collect())
}

impl State {
    fn own(&mut self, w: u32) -> Option<Who> {
        if !self.who.contains_key(&w) {
            let o = self.who.remove(&0)?;
            self.who.insert(w, o);
        }
        self.who.get(&w).cloned()
    }

    /// 읽은 발견물을 캐릭터에 적는다. 아직 고르지 않았으면 모아 둔다 → 새로 적었나
    fn put(&mut self, l: Vec<(u32, u32)>) -> bool {
        let mut new = false;
        for (id, w) in l {
            let Some((i, to)) = self.own(w) else {
                self.hold.push((id, w));
                continue;
            };
            for c in std::iter::once(i).chain(to) {
                if self.c[c].v.insert(id) {
                    self.c[c].pv.insert(id);
                    new = true;
                }
            }
        }
        new
    }

    /// 새로 읽은 것을 적는다
    fn take(&mut self, hub: &Hub) {
        let (found, atlas) = hub.since(self.from);
        self.from += found.len();
        let mut new = self.put(found);
        for (w, turn, v) in atlas {
            if self.wa.get(&w).is_some_and(|o| o.0 == turn && o.1 == v) {
                continue;
            }
            let Some((i, _)) = self.own(w) else { continue };
            let old = self.wa.insert(w, (turn, v.clone())).filter(|o| o.0 == turn).map_or(vec![], |o| o.1.into_bytes());
            for (k, n) in v.bytes().enumerate() {
                if n != b'.' && old.get(k) != Some(&n) && self.c[i].a.get(k) != Some(&n) {
                    set(&mut self.c[i].a, k, n);
                    set(&mut self.c[i].pa, k, n);
                    new = true;
                }
            }
        }
        for (w, turn, v) in hub.memos() {
            if self.wm.get(&w).is_some_and(|o| o.0 == turn && o.1 == v) {
                continue;
            }
            let Some((i, _)) = self.own(w) else { continue };
            // 못 모은 것으로 되돌리지 않는다: 더하기만
            for (a, l) in &v {
                for k in l {
                    if self.c[i].m.entry(*a).or_default().insert(k.clone()) {
                        self.c[i].pm.entry(*a).or_default().insert(k.clone());
                        new = true;
                    }
                }
            }
            self.wm.insert(w, (turn, v));
        }
        self.seq += new as u64;
        self.dirty |= new;
    }

    /// 웹에 줄 것을 hub 에 놓는다 → 패널에 보일 것
    fn show(&self, hub: &Hub) -> Value {
        let (w, asked) = hub.now();
        hub.who(self.who.keys().copied().collect());
        let now = self.who.get(&w).or(self.who.get(&0));
        let c: serde_json::Map<_, _> = self.c.iter().enumerate().filter(|(_, c)| c.named || !c.pv.is_empty() || !c.pa.is_empty() || !c.pm.is_empty()).map(|(i, c)| {
            let mut o = json!({ "v": hex(&c.pv), "a": text(&c.pa) });
            if c.named {
                o["n"] = json!(c.name);
            }
            if !c.pm.is_empty() {
                o["m"] = memo_json(&c.pm);
            }
            (i.to_string(), o)
        }).collect();
        hub.set_reg(json!({ "seq": self.seq.to_string(), "now": now.map(|o| json!({ "i": o.0, "to": o.1, "p": self.at })), "c": c }));
        // 고를 창: 고르지 않고 읽는 창 → 고른 창 → 아직 모름
        let open = asked.filter(|w| !self.who.contains_key(w) && !self.who.contains_key(&0));
        let t = open.unwrap_or(if self.who.contains_key(&w) { w } else { 0 });
        let who = self.who.get(&t).unwrap_or(&self.last);
        let ch = &self.c[who.0];
        let left: usize = self.c.iter().map(|c| c.pv.len() + c.pa.iter().filter(|c| **c != b'.').count() + c.pm.values().map(|l| l.len()).sum::<usize>()).sum();
        let mut dex = json!({ "v": hex(&ch.v), "a": text(&ch.a) });
        if !ch.m.is_empty() {
            dex["m"] = memo_json(&ch.m);
        }
        json!({
            "kind": "book", "names": self.c.iter().map(|c| &c.name).collect::<Vec<_>>(), "lk": self.lk,
            "w": t, "need": open.is_some() || self.who.is_empty(), "ask": open.is_some(), "multi": open.is_some() && !self.who.is_empty(),
            "i": who.0, "to": who.1, "left": left, "met": self.met, "dex": dex,
        })
    }
}

impl Book {
    pub fn open(file: PathBuf) -> Self {
        let v: Value = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut s = State::default();
        for (i, c) in s.c.iter_mut().enumerate() {
            let o = &v["c"][i];
            let name = clip(o["n"].as_str().unwrap_or(""));
            *c = Char { name: if name.is_empty() { format!("{}번 캐릭", i + 1) } else { name }, named: o["named"] == true, v: unhex(&o["v"]), a: marks(&o["a"]), pv: unhex(&o["pv"]), pa: marks(&o["pa"]), m: memo_of(&o["m"]), pm: memo_of(&o["pm"]) };
            s.lk[i] = v["lk"][i] == true;
        }
        s.last = who_of(&v["last"]);
        s.met = v["met"] == true;
        s.seq = ms(); // 다시 켜도 앞의 번호와 겹치지 않게
        Book { file, m: Mutex::new(s) }
    }

    pub fn save(&self) {
        let mut s = self.m.lock().unwrap();
        (s.dirty, s.saved) = (false, Some(Instant::now()));
        let c: Vec<_> = s.c.iter().map(|c| json!({ "n": c.name, "named": c.named, "v": hex(&c.v), "a": text(&c.a), "pv": hex(&c.pv), "pa": text(&c.pa), "m": memo_json(&c.m), "pm": memo_json(&c.pm) })).collect();
        let t = self.file.with_extension("tmp");
        let r = std::fs::write(&t, json!({ "c": c, "met": s.met, "lk": s.lk, "last": { "i": s.last.0, "to": s.last.1 } }).to_string()).and_then(|_| std::fs::rename(&t, &self.file));
        if let Err(e) = r {
            crate::log(&format!("[기록] 저장하지 못함 · {e}"));
        }
    }

    /// 새로 읽은 것을 적고 저장한다 → 패널에 보일 것
    pub fn step(&self, hub: &Hub) -> Value {
        let mut s = self.m.lock().unwrap();
        s.take(hub);
        let v = s.show(hub);
        let save = s.dirty && s.saved.is_none_or(|t| t.elapsed() > Duration::from_secs(1));
        drop(s);
        if save {
            self.save();
        }
        v
    }

    /// 고속 스캔을 켰다: 어느 캐릭터에 등록할지 다시 묻는다 (2027-01-01 사용자)
    pub fn ask(&self, hub: &Hub) {
        let mut s = self.m.lock().unwrap();
        s.take(hub);
        let l = std::mem::take(&mut s.who);
        s.prev.extend(l.into_iter().filter(|x| x.0 != 0));
        hub.ask();
    }

    /// 패널에서 골랐다: {w: 게임 창, i: 캐릭터, to: 함께 등록할 캐릭터들, n: 이름}
    pub fn pick(&self, hub: &Hub, d: &Value) {
        let mut s = self.m.lock().unwrap();
        s.take(hub);
        let (w, who) = (d["w"].as_u64().unwrap_or(0) as u32, who_of(d));
        // 다른 캐릭터로 바꾸거나 함께 등록할 캐릭터를 더했다: 그 창을 처음부터 다시 읽는다
        let other = |o: &Who| o.0 != who.0 || who.1.iter().any(|c| !o.1.contains(c));
        if let Some(o) = s.who.get(&w) {
            if other(o) {
                hub.next(w);
            }
        } else {
            // 다시 물은 뒤. w 가 0 이면 어느 창이 가져갈지 모르니 모두 본다
            s.prev.iter().filter(|(k, o)| (w == 0 || **k == w) && other(o)).for_each(|(k, _)| hub.next(*k));
        }
        let n = clip(d["n"].as_str().unwrap_or(""));
        let c = &mut s.c[who.0];
        if !n.is_empty() && n != c.name {
            (c.name, c.named) = (n, true);
        }
        if w != 0 {
            s.who.remove(&0);
        }
        crate::log(&format!("[캐릭터] {}번에 등록한다", who.0 + 1));
        s.last = who.clone();
        s.who.insert(w, who);
        s.at = ms();
        let l = std::mem::take(&mut s.hold);
        s.put(l);
        s.seq += 1;
        s.dirty = true;
    }

    /// 모험웹이 알려 온 지금 도감: {seq, lk: [..], c: [{n, v, a, mm}]}. seq 가 지금 것이면 줄 것을 모두 받아 저장한 것이다.
    /// mm(메모리얼)을 모르는 예전 웹이면 메모리얼은 아직 등록하지 않은 것으로 남긴다
    pub fn sync(&self, d: &Value) {
        let mut s = self.m.lock().unwrap();
        let all = d["seq"].as_str() == Some(&s.seq.to_string());
        for (i, o) in d["c"].as_array().into_iter().flatten().take(N).enumerate() {
            s.lk[i] = d["lk"][i] == true;
            let c = &mut s.c[i];
            if all {
                c.pv.clear();
                c.pa.clear();
                c.named = false;
                if o["mm"].is_object() {
                    c.pm.clear();
                }
            }
            if o["mm"].is_object() {
                c.m = memo_of(&o["mm"]);
                for (a, l) in &c.pm {
                    c.m.entry(*a).or_default().extend(l.iter().cloned());
                }
            }
            let n = clip(o["n"].as_str().unwrap_or(""));
            if !c.named && !n.is_empty() {
                c.name = n;
            }
            (c.v, c.a) = (unhex(&o["v"]), marks(&o["a"]));
            c.v.extend(&c.pv);
            for (k, m) in c.pa.iter().enumerate().filter(|x| *x.1 != b'.') {
                set(&mut c.a, k, *m);
            }
        }
        (s.met, s.dirty) = (true, true);
    }
}
