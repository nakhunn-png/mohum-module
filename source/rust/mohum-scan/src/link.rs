//! 모험웹과 이 PC 안에서 잇기: 127.0.0.1 의 GET /found (SSE) · POST /sync (모듈) · /quit · /next?w=창번호 · /who?w=등록한 창 번호들. 받는 쪽은 mohum/app.js 의 스캐너 부분.
//! 인터넷에는 아무것도 올리지 않는다. 모험웹 주소에서 온 요청만 받는다.
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const ORIGINS: [&str; 3] = ["https://mohum-dho.web.app", "http://localhost:8792", "http://127.0.0.1:8792"];
/// 38765~38784 는 네비 자리라 웹이 받지 않는다
const PORT: u16 = 38790;

#[derive(Default)]
struct State {
    ver: u64,
    /// 읽은 차례대로 (발견물, 창 번호)
    found: Vec<(u32, u32)>,
    /// 창마다 지금까지 읽은 발견물
    seen: HashMap<u32, HashSet<u32>>,
    /// 창마다 게임에 적힌 전체 발견 수 (분류 화면의 망원경 옆 숫자)
    total: HashMap<u32, u32>,
    /// 창마다 '다음 캐릭터'를 누른 횟수
    turn: HashMap<u32, u32>,
    /// 창마다 월드 아틀라스에서 읽은 것: atlas.tsv 의 P 차례로 한 글자씩 (. 못 봄, 0 안 함, 1 하는 중, 2 끝)
    atlas: HashMap<u32, String>,
    /// 창·게임 분류마다: 읽은 발견물, 게임에 적힌 수(망원경 옆), 클릭해야 가릴 수 있는 이름
    cats: HashMap<(u32, String), (HashSet<u32>, Option<u32>, Vec<String>)>,
    /// 창·게임 분류마다: 이름이 같은 발견물이 적힌 줄들
    twins: HashMap<(u32, String), Vec<Twin>>,
    /// 웹에서 등록할 캐릭터를 정한 창들. 0 = 어느 창이든 (아직 읽은 창이 없을 때 정해 둔 것)
    who: HashSet<u32>,
    /// 등록할 캐릭터를 정하라고 게임 화면에 알린 창
    asked: Option<u32>,
    /// 창마다 월드 아틀라스에서 (다 읽은 지역, 모든 지역)
    regions: HashMap<u32, (usize, usize)>,
    /// 창마다 메모리얼 앨범에서 읽은 것: 앨범 번호 → 모은 물건의 열쇠 (memo.rs)
    memo: HashMap<u32, BTreeMap<u32, BTreeSet<String>>>,
    /// 창마다 (읽은 앨범 수, 다 모은 앨범 수)
    albums: HashMap<u32, (usize, usize)>,
    /// 모듈: 모험웹에 등록할 것 (mohum-mod 의 book.rs 가 만든다)
    reg: serde_json::Value,
    open: bool,
    st: &'static str,
    /// 마지막으로 읽은 창
    w: u32,
}

/// 이름이 같은 발견물이 적힌 줄. 이름으로는 못 가리니 가까운 다른 발견물에서 몇 줄 떨어졌는지로 알아본다
struct Twin {
    name: String,
    near: HashSet<(u32, i64)>,
    /// 어느 발견물인지 읽었나
    got: bool,
}

pub struct Hub {
    m: Mutex<State>,
    cv: Condvar,
    sid: String,
    pub quit: Box<dyn Fn() + Send + Sync>,
    /// Navigator 모듈이나 스캐너 창이면 true: 캐릭터를 웹이 아니라 그 창에서 정한다
    module: bool,
    /// 모듈: 모험웹이 지금 도감을 알려 왔다
    sync: Box<dyn Fn(serde_json::Value) + Send + Sync>,
    /// 모듈 전체를 끄면 웹과도 끊는다
    on: AtomicBool,
    /// 모듈에서 스캐너만 꺼 두었다: 읽어 둔 것을 등록하도록 웹과는 이어 두고 상태만 off 로 알린다
    rest: AtomicBool,
    /// 웹의 안내 글에 쓸 이름. 모듈이면 "모듈", 따로 뜨는 스캐너 창이면 "스캐너". 웹은 둘 다 캐릭터를 묻지 않는다
    prog: &'static str,
}

impl Hub {
    pub fn new(sid: String, quit: impl Fn() + Send + Sync + 'static) -> Self {
        Hub { m: Mutex::new(State { st: "none", ..Default::default() }), cv: Condvar::new(), sid, quit: Box::new(quit), module: false, sync: Box::new(|_| ()), on: AtomicBool::new(true), rest: AtomicBool::new(false), prog: "모듈" }
    }

    #[allow(dead_code)] // 모듈만 쓴다
    pub fn for_module(self, sync: impl Fn(serde_json::Value) + Send + Sync + 'static) -> Self {
        Hub { module: true, sync: Box::new(sync), ..self }
    }

    /// 따로 뜨는 스캐너 창: 모듈처럼 캐릭터를 이쪽에서 정한다
    #[allow(dead_code)]
    pub fn named(self, prog: &'static str) -> Self {
        Hub { prog, ..self }
    }

    pub fn prog(&self) -> &'static str {
        self.prog
    }

    #[allow(dead_code)] // 모듈만 쓴다
    pub fn set_on(&self, on: bool) {
        if self.on.swap(on, Ordering::SeqCst) != on {
            self.change(|_| true);
        }
    }

    #[allow(dead_code)] // 모듈만 쓴다
    pub fn set_rest(&self, rest: bool) {
        if self.rest.swap(rest, Ordering::SeqCst) != rest {
            self.change(|_| true);
        }
    }

    /// 월드 아틀라스에서 다 읽은 지역 수
    pub fn region(&self, w: u32, n: (usize, usize)) {
        let mut g = self.m.lock().unwrap();
        g.w = w;
        g.regions.insert(w, n);
    }

    /// 메모리얼 앨범에서 읽은 것. 읽는 사이에 다음 캐릭터로 넘어갔으면 버린다. n = (읽은 앨범 수, 다 모은 앨범 수)
    #[allow(dead_code)]
    pub fn memo(&self, w: u32, turn: u32, l: &[(u32, Vec<String>)], n: (usize, usize)) {
        self.change(|s| {
            if s.turn.get(&w).copied().unwrap_or(0) != turn {
                return false;
            }
            s.w = w;
            let mut new = s.albums.insert(w, n) != Some(n);
            let m = s.memo.entry(w).or_default();
            for (a, k) in l {
                let e = m.entry(*a).or_default();
                for k in k {
                    new |= e.insert(k.clone());
                }
            }
            new
        });
    }

    /// 창마다 (차례, 메모리얼에서 읽은 것)
    #[allow(dead_code)]
    pub fn memos(&self) -> Vec<(u32, u32, BTreeMap<u32, BTreeSet<String>>)> {
        let s = self.m.lock().unwrap();
        s.memo.iter().map(|(w, m)| (*w, s.turn.get(w).copied().unwrap_or(0), m.clone())).collect()
    }

    /// 모듈 패널에 보일 것
    #[allow(dead_code)]
    pub fn panel(&self) -> serde_json::Value {
        let s = self.m.lock().unwrap();
        let ask = s.asked.is_some_and(|w| !s.who.contains(&0) && !s.who.contains(&w));
        let (g, gn) = s.regions.get(&s.w).copied().unwrap_or((0, 0));
        json!({ "st": s.st, "ask": ask, "r": s.seen.get(&s.w).map_or(0, |x| x.len()), "t": s.total.get(&s.w), "g": g, "gn": gn, "m": s.albums.get(&s.w).map_or(0, |a| a.0), "mf": s.albums.get(&s.w).map_or(0, |a| a.1) })
    }

    /// from 번째부터 읽은 (발견물, 창), 창마다 월드 아틀라스 (창, 차례, 값)
    #[allow(dead_code)]
    pub fn since(&self, from: usize) -> (Vec<(u32, u32)>, Vec<(u32, u32, String)>) {
        let s = self.m.lock().unwrap();
        (s.found[from..].to_vec(), s.atlas.iter().map(|(w, v)| (*w, s.turn.get(w).copied().unwrap_or(0), v.clone())).collect())
    }

    /// 마지막으로 읽은 창, 등록할 캐릭터를 물은 창
    #[allow(dead_code)]
    pub fn now(&self) -> (u32, Option<u32>) {
        let s = self.m.lock().unwrap();
        (s.w, s.asked)
    }

    #[allow(dead_code)]
    pub fn set_reg(&self, v: serde_json::Value) {
        self.change(|s| {
            let c = s.reg != v;
            s.reg = v;
            c
        });
    }

    #[allow(dead_code)] // 시험만 쓴다
    pub fn reg(&self) -> serde_json::Value {
        self.m.lock().unwrap().reg.clone()
    }

    pub fn is_module(&self) -> bool {
        self.module
    }

    fn change(&self, f: impl FnOnce(&mut State) -> bool) -> bool {
        let mut g = self.m.lock().unwrap();
        let c = f(&mut g);
        if c {
            g.ver += 1;
            self.cv.notify_all();
        }
        c
    }

    /// 새로 읽은 발견물이면 true
    pub fn add(&self, w: u32, id: u32) -> bool {
        self.change(|s| {
            let new = s.seen.entry(w).or_default().insert(id);
            if new {
                s.found.push((id, w));
                s.w = w;
            }
            new
        })
    }

    /// 게임에 적힌 전체 발견 수. 바뀌었으면 true
    pub fn total(&self, w: u32, t: u32) -> bool {
        self.change(|s| {
            let c = s.total.insert(w, t) != Some(t);
            let m = s.w != w;
            s.w = w;
            c | m
        })
    }

    /// 지금 상태 (none 게임 없음 / back 뒤에 있음 / shot 화면이 까맣다 / look 목록이 안 보임 / cats 분류 화면 / map 세계지도(월드 아틀라스) / memo 메모리얼 앨범 / row 고른 줄 없음 / read 읽는 중). 바뀌면 true
    pub fn status(&self, st: &'static str, open: bool) -> bool {
        self.change(|s| {
            let c = s.st != st || s.open != open;
            (s.st, s.open) = (st, open);
            c
        })
    }

    /// 그 창에서 다음 캐릭터를 읽는다: 처음부터 다시 센다
    pub fn next(&self, w: u32) {
        self.next_atlas(w);
        self.change(|s| {
            s.cats.retain(|k, _| k.0 != w);
            s.twins.retain(|k, _| k.0 != w);
            s.memo.remove(&w);
            s.albums.remove(&w);
            s.seen.remove(&w).is_some() | s.total.remove(&w).is_some()
        });
    }

    /// 월드 아틀라스만 처음부터 다시 읽는다 (웹에서 [재스캔]을 누르거나 등록할 캐릭터를 바꿨을 때)
    pub fn next_atlas(&self, w: u32) {
        self.change(|s| {
            *s.turn.entry(w).or_default() += 1;
            s.regions.remove(&w);
            s.atlas.remove(&w).is_some()
        });
    }

    /// 월드 아틀라스에서 읽은 것. 읽는 사이에 다음 캐릭터로 넘어갔으면 버린다
    pub fn atlas(&self, w: u32, turn: u32, v: String) {
        self.change(|s| s.turn.get(&w).copied().unwrap_or(0) == turn && s.atlas.insert(w, v.clone()) != Some(v));
    }

    pub fn turn(&self, w: u32) -> u32 {
        self.m.lock().unwrap().turn.get(&w).copied().unwrap_or(0)
    }

    /// 웹에서 등록할 캐릭터를 정한 창들이 바뀌었다
    pub fn who(&self, l: HashSet<u32>) {
        self.m.lock().unwrap().who = l;
    }

    /// 등록할 캐릭터를 처음부터 다시 묻는다
    #[allow(dead_code)]
    pub fn ask(&self) {
        let mut g = self.m.lock().unwrap();
        g.who.clear();
        g.asked = None;
    }

    /// 이 창을 몇 번 캐릭터에 등록할지 정해야 하나. 정하기 전에는 읽지 않는다 (scan.rs, 2027-01-01 사용자).
    /// 모듈과 스캐너 창은 무엇을 열었든 바로 묻는다. 웹에서 정하던 때에는,
    /// 다른 창은 정했으면, 이 창에서는 발견물이나 세계지도를 열었을 때만 (여러 클라)
    pub fn unset(&self, w: u32) -> bool {
        let mut g = self.m.lock().unwrap();
        let reading = g.open || matches!(g.st, "cats" | "map" | "row" | "memo");
        let ask = !g.who.contains(&0) && !g.who.contains(&w) && (g.who.is_empty() || self.module || reading);
        if ask {
            g.asked = Some(w);
        }
        ask
    }

    pub fn is_open(&self) -> bool {
        self.m.lock().unwrap().open
    }

    /// 게임의 그 분류 목록에서 읽은 발견물
    pub fn put(&self, w: u32, cat: &str, id: u32) {
        self.m.lock().unwrap().cats.entry((w, cat.into())).or_default().0.insert(id);
    }

    /// 분류 화면에 적힌 수. 바뀌었으면 true
    pub fn need(&self, w: u32, cat: &str, n: u32) -> bool {
        self.m.lock().unwrap().cats.entry((w, cat.into())).or_default().1.replace(n) != Some(n)
    }

    /// 이름이 같아 클릭해야 가릴 수 있는 발견물을 넣거나(on) 뺀다
    pub fn same(&self, w: u32, cat: &str, name: &str, on: bool) {
        let mut g = self.m.lock().unwrap();
        let l = &mut g.cats.entry((w, cat.into())).or_default().2;
        l.retain(|n| n != name);
        if on {
            l.push(name.into());
        }
    }

    /// 이름이 같은 발견물이 적힌 줄을 보았다 (got = 어느 것인지 읽음) → 전에라도 읽은 줄이면 true
    pub fn twin(&self, w: u32, cat: &str, name: &str, near: &[(u32, i64)], got: bool) -> bool {
        if near.is_empty() {
            return got;
        }
        let mut g = self.m.lock().unwrap();
        let l = g.twins.entry((w, cat.into())).or_default();
        let mut t = Twin { name: name.into(), near: near.iter().copied().collect(), got };
        l.retain(|o| {
            let same = o.name == t.name && !o.near.is_disjoint(&t.near);
            if same {
                t.near.extend(&o.near);
                t.got |= o.got;
            }
            !same
        });
        let got = t.got;
        l.push(t);
        got
    }

    /// 지금까지 본 그 이름의 줄을 모두 읽었나
    pub fn settled(&self, w: u32, cat: &str, name: &str) -> bool {
        let g = self.m.lock().unwrap();
        let mut l = g.twins.get(&(w, cat.into())).into_iter().flatten().filter(|t| t.name == name).peekable();
        l.peek().is_some() && l.all(|t| t.got)
    }

    /// 그 분류에서 (읽은 수, 게임에 적힌 수, 클릭해야 할 이름)
    pub fn cat(&self, w: u32, cat: &str) -> (usize, Option<u32>, Vec<String>) {
        self.m.lock().unwrap().cats.get(&(w, cat.into())).map_or((0, None, vec![]), |c| (c.0.len(), c.1, c.2.clone()))
    }

    /// 그 창에서 이 발견물들을 모두 읽었나
    pub fn has(&self, w: u32, ids: &[u32]) -> bool {
        self.m.lock().unwrap().seen.get(&w).is_some_and(|s| ids.iter().all(|i| s.contains(i)))
    }

    pub fn count(&self, w: u32) -> usize {
        self.m.lock().unwrap().seen.get(&w).map_or(0, |s| s.len())
    }

    /// 판이 바뀔 때까지 기다린다 → (판, 보낼 값, 다음에 보낼 자리)
    fn wait(&self, ver: u64, from: usize, t: Duration) -> (u64, String, usize) {
        let g = self.m.lock().unwrap();
        let (s, _) = self.cv.wait_timeout_while(g, t, |g| g.ver == ver).unwrap();
        let new = &s.found[from..];
        // t = 게임에 적힌 전체 발견 수 (아직 못 봤으면 0). 다 등록했는지는 웹이 도감에 등록된 수와 견줘서 정한다. done 은 예전 웹이 본다
        let (t, r) = (s.total.get(&s.w).copied().unwrap_or(0), s.seen.get(&s.w).map_or(0, |x| x.len()));
        let wa: serde_json::Map<_, _> = s.atlas.iter().map(|(w, v)| (w.to_string(), json!([s.turn.get(w).copied().unwrap_or(0), v]))).collect();
        let mut o = json!({
            "ver": crate::VERSION, "sid": self.sid, "from": from, "n": s.found.len(),
            "all": {"w": s.w.max(1).to_string(), "t": t, "r": r, "done": t > 0 && r >= t as usize},
            "open": s.open, "st": s.st, "wa": wa,
            "found": new.iter().map(|f| f.0).collect::<Vec<_>>(), "w": new.iter().map(|f| f.1).collect::<Vec<_>>(),
        });
        if self.module {
            o["app"] = json!("모듈");
            o["prog"] = json!(self.prog);
            o["reg"] = s.reg.clone();
            if self.rest.load(Ordering::SeqCst) {
                (o["st"], o["open"]) = (json!("off"), json!(false));
            }
        }
        (s.ver, o.to_string(), s.found.len())
    }
}

/// 열린 자리 (0 = 아직 없음)
static OPEN: AtomicU16 = AtomicU16::new(0);

/// 방송용 주소
pub fn cast() -> Option<String> {
    Some(OPEN.load(Ordering::SeqCst)).filter(|p| *p > 0).map(crate::cast::url)
}

pub fn start(hub: Arc<Hub>) -> Option<u16> {
    let l = (PORT..PORT + 20).find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok())?;
    let port = l.local_addr().ok()?.port();
    OPEN.store(port, Ordering::SeqCst);
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let hub = hub.clone();
            std::thread::spawn(move || {
                let _ = handle(s, &hub);
            });
        }
    });
    Some(port)
}

fn handle(mut s: TcpStream, hub: &Hub) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut r = BufReader::new(s.try_clone()?);
    let mut first = String::new();
    r.read_line(&mut first)?;
    let (mut origin, mut host, mut len) = (String::new(), String::new(), 0usize);
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("origin") {
                origin = v.trim().to_string();
            } else if k.trim().eq_ignore_ascii_case("host") {
                host = v.trim().to_string();
            } else if k.trim().eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0).min(1_048_576);
            }
        }
    }
    let mut it = first.split_whitespace();
    let (method, url) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
    if crate::cast::serve(&mut s, method, url, &origin, &host)? {
        return Ok(()); // OBS 의 방송용 주소
    }
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    if !ORIGINS.contains(&origin.as_str()) {
        return s.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    let cors = format!("Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Private-Network: true\r\nVary: Origin\r\n");
    let empty = |code: &str, more: &str| format!("HTTP/1.1 {code}\r\n{cors}{more}Content-Length: 0\r\nConnection: close\r\n\r\n");
    match (method, path) {
        ("OPTIONS", _) => s.write_all(empty("204 No Content", "Access-Control-Allow-Methods: GET\r\nAccess-Control-Allow-Headers: *\r\nAccess-Control-Max-Age: 86400\r\n").as_bytes()),
        ("GET", "/quit") => {
            s.write_all(empty("200 OK", "").as_bytes())?;
            s.flush()?;
            crate::log("[꺼짐] 웹에서 끔");
            (hub.quit)();
            Ok(())
        }
        ("GET", "/next") => {
            if let Some(w) = query.split('&').find_map(|q| q.strip_prefix("w=")).and_then(|v| v.parse().ok()) {
                if query.split('&').any(|q| q == "a=1") {
                    crate::log("[재스캔] 월드 아틀라스를 처음부터 읽는다");
                    hub.next_atlas(w);
                } else {
                    crate::log("[다음 캐릭터] 개수를 처음부터 센다");
                    hub.next(w);
                }
            }
            s.write_all(empty("200 OK", "").as_bytes())
        }
        ("GET", "/who") => {
            let l = query.split('&').find_map(|q| q.strip_prefix("w=")).unwrap_or("");
            if !hub.module {
                hub.who(l.split(',').filter_map(|v| v.parse().ok()).collect()); // 모듈은 패널에서 정한다
            }
            s.write_all(empty("200 OK", "").as_bytes())
        }
        ("POST", "/sync") if hub.module => {
            // 모험웹의 지금 도감 (이름도 있어서 주소가 아니라 본문으로 받는다)
            let mut b = vec![0u8; len];
            r.read_exact(&mut b)?;
            let Ok(v) = serde_json::from_slice(&b) else { return s.write_all(empty("400 Bad Request", "").as_bytes()) };
            (hub.sync)(v);
            s.write_all(empty("200 OK", "").as_bytes())
        }
        ("GET", "/found") if !hub.on.load(Ordering::SeqCst) => s.write_all(empty("503 Service Unavailable", "").as_bytes()),
        ("GET", "/found") => {
            s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store\r\n{cors}Connection: close\r\n\r\n").as_bytes())?;
            s.set_nodelay(true)?;
            let (mut ver, mut from) = (u64::MAX, 0);
            loop {
                let (v, o, n) = hub.wait(ver, from, Duration::from_secs(15));
                if !hub.on.load(Ordering::SeqCst) {
                    return Ok(()); // 모듈을 껐다
                }
                if v == ver {
                    s.write_all(b": keep-alive\n\n")?;
                } else {
                    s.write_all(format!("data: {o}\n\n").as_bytes())?;
                    (ver, from) = (v, n);
                }
                s.flush()?;
            }
        }
        _ => s.write_all(empty("404 Not Found", "").as_bytes()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn get(port: u16, path: &str, origin: &str) -> TcpStream {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        c.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nOrigin: {origin}\r\n\r\n").as_bytes()).unwrap();
        c
    }

    /// `n` 번째 data 줄까지 읽는다
    fn data(c: &mut TcpStream, got: &mut String, n: usize) -> serde_json::Value {
        let mut b = [0u8; 1024];
        while got.matches("data: ").count() < n || !got.ends_with("\n\n") {
            let k = c.read(&mut b).unwrap();
            assert!(k > 0);
            got.push_str(&String::from_utf8_lossy(&b[..k]));
        }
        serde_json::from_str(got.split("data: ").nth(n).unwrap().trim()).unwrap()
    }

    /// OBS 의 방송용 주소는 Origin 없이, 이 PC 의 주소로 물을 때만. 나머지 길은 예전처럼 막는다
    #[test]
    fn cast_without_origin() {
        let _one = crate::cast::module_tests::ONE.lock();
        let port = start(Arc::new(Hub::new("t".into(), || {}))).unwrap();
        assert_eq!(cast(), Some(format!("http://127.0.0.1:{}/cast", OPEN.load(Ordering::SeqCst))));
        for (path, more, want) in [("/cast", "", "200"), ("/cast.bin", "", "200"), ("/found", "", "403"), ("/quit", "", "403"), ("/cast", "Origin: https://example.com\r\n", "403")] {
            let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
            c.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{more}\r\n").as_bytes()).unwrap();
            let mut b = [0u8; 12];
            c.read_exact(&mut b).unwrap();
            assert_eq!(std::str::from_utf8(&b).unwrap(), format!("HTTP/1.1 {want}"), "{path} {more}");
        }
    }

    #[test]
    fn talks_to_web() {
        let _one = crate::cast::module_tests::ONE.lock();
        let hub = Arc::new(Hub::new("s1".into(), || {}));
        assert!(hub.add(1, 100) && !hub.add(1, 100) && hub.add(2, 100));
        let port = start(hub.clone()).unwrap();
        let (mut c, mut got) = (get(port, "/found", ORIGINS[0]), String::new());
        let d = data(&mut c, &mut got, 1);
        assert_eq!((&d["from"], &d["found"], &d["w"], &d["sid"]), (&json!(0), &json!([100, 100]), &json!([1, 2]), &json!("s1")));
        hub.add(1, 7);
        let d = data(&mut c, &mut got, 2);
        assert_eq!((&d["from"], &d["found"]), (&json!(2), &json!([7])));
        // 분류 화면의 전체 발견 수
        assert!(hub.total(1, 2) && !hub.total(1, 2));
        let d = data(&mut c, &mut got, 3);
        assert_eq!((&d["all"]["w"], &d["all"]["t"], &d["all"]["r"], &d["all"]["done"]), (&json!("1"), &json!(2), &json!(2), &json!(true)));
        // 다음 캐릭터: 같은 발견물도 다시 보낸다
        let mut s = String::new();
        get(port, "/next?w=1", ORIGINS[0]).read_to_string(&mut s).unwrap();
        assert!(s.starts_with("HTTP/1.1 200") && hub.count(1) == 0 && hub.add(1, 100));
        // 월드 아틀라스: 넘어가기 전 차례의 것은 버린다
        hub.atlas(1, 0, "22".into());
        assert!(hub.m.lock().unwrap().atlas.is_empty());
        hub.atlas(1, 1, ".12".into());
        let (mut c, mut got) = (get(port, "/found", ORIGINS[0]), String::new());
        assert_eq!(data(&mut c, &mut got, 1)["wa"], json!({"1": [1, ".12"]}));
        s.clear();
        get(port, "/next?w=1&a=1", ORIGINS[0]).read_to_string(&mut s).unwrap();
        assert!(hub.count(1) == 1 && hub.turn(1) == 2 && hub.m.lock().unwrap().atlas.is_empty());
        // 등록할 캐릭터를 정한 창
        assert!(hub.unset(1) && hub.unset(2));
        for (q, one, two) in [("0", false, false), ("1", false, false), ("", true, true), ("2,1", false, false), ("1", false, false)] {
            s.clear();
            get(port, &format!("/who?w={q}"), ORIGINS[0]).read_to_string(&mut s).unwrap();
            assert!(s.starts_with("HTTP/1.1 200"));
            assert_eq!((hub.unset(1), hub.unset(2)), (one, two), "{q}");
        }
        // 다른 창만 정했으면, 이 창에서는 발견물·세계지도를 열었을 때만
        hub.status("cats", false);
        assert!(!hub.unset(1) && hub.unset(2));
        s.clear();
        get(port, "/who?w=", "https://example.com").read_to_string(&mut s).unwrap();
        assert!(s.starts_with("HTTP/1.1 403") && !hub.unset(1));
        // 다른 사이트는 못 읽고 못 끈다
        s.clear();
        get(port, "/quit", "https://example.com").read_to_string(&mut s).unwrap();
        assert!(s.starts_with("HTTP/1.1 403"));
    }
}
