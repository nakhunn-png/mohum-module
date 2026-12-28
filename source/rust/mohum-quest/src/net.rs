//! 「스캔 내역 서버로 전송」: 단추를 눌렀을 때만, 모은 기록을 모험웹 DB(mohum-dho-db)의 questScan/<익명 번호> 에 통째로 올린다.
//! 보내는 것은 칸·의뢰소·퀘스트 이름·번호·본 횟수뿐이다 (캐릭터 이름이나 PC 정보는 없다)
use super::beside;
use super::book::Line;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::c_void;

const DB: &str = "https://mohum-dho-db-default-rtdb.asia-southeast1.firebasedatabase.app";
/// 브라우저에도 공개되는 Firebase 웹 키 (비밀번호가 아니다. mohum/com.js 와 같음)
const AK: &str = "AIzaSyAei2zxfsJlM_WNy8oprCi0mscks80RoA8";
const UA: &str = "Mohum-Quest/0.1";
/// 익명 로그인을 다시 쓰려고 저장하는 파일. 지우면 새 번호로 올라간다
const KEY: &str = "서버 로그인.txt";

#[derive(Debug)]
pub struct HttpError {
    /// HTTP 상태 번호 (연결 실패는 0)
    pub code: u16,
    pub msg: String,
}

/// https 요청 하나. body: (Content-Type, 내용)
pub fn http(method: &str, url: &str, body: Option<(&str, Vec<u8>)>) -> Result<Vec<u8>, HttpError> {
    use windows::Win32::Networking::WinHttp::*;
    use windows::core::PCWSTR;
    let err = |msg: String| HttpError { code: 0, msg };
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| err(format!("https 주소가 아님: {url}")))?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    struct H(*mut c_void);
    impl Drop for H {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }
    unsafe {
        let ua = super::wide(UA);
        let ses = H(WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if ses.0.is_null() {
            return Err(err(format!(
                "인터넷 연결을 열지 못함: {}",
                windows::core::Error::from_win32()
            )));
        }
        let _ = WinHttpSetTimeouts(ses.0, 15000, 15000, 15000, 15000);
        let hw = super::wide(host);
        let con = H(WinHttpConnect(
            ses.0,
            PCWSTR(hw.as_ptr()),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ));
        if con.0.is_null() {
            return Err(err(format!(
                "{host} 에 연결하지 못함: {}",
                windows::core::Error::from_win32()
            )));
        }
        let (mw, pw) = (super::wide(method), super::wide(path));
        let req = H(WinHttpOpenRequest(
            con.0,
            PCWSTR(mw.as_ptr()),
            PCWSTR(pw.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            return Err(err(format!(
                "요청을 만들지 못함: {}",
                windows::core::Error::from_win32()
            )));
        }
        let (hdr, data) = match &body {
            Some((ct, b)) => (format!("Content-Type: {ct}\r\n"), b.as_slice()),
            None => (String::new(), &[][..]),
        };
        let hdr_w: Vec<u16> = hdr.encode_utf16().collect();
        WinHttpSendRequest(
            req.0,
            if hdr_w.is_empty() { None } else { Some(&hdr_w) },
            if data.is_empty() {
                None
            } else {
                Some(data.as_ptr() as *const c_void)
            },
            data.len() as u32,
            data.len() as u32,
            0,
        )
        .map_err(|e| err(format!("보내지 못함: {e}")))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut())
            .map_err(|e| err(format!("응답이 없음: {e}")))?;
        let mut code: u32 = 0;
        let mut len = 4u32;
        let _ = WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut code as *mut u32 as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        );
        let mut out = Vec::new();
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(req.0, &mut avail).is_err() || avail == 0 {
                break;
            }
            let mut buf = vec![0u8; avail as usize];
            let mut got = 0u32;
            if WinHttpReadData(req.0, buf.as_mut_ptr() as *mut c_void, avail, &mut got).is_err()
                || got == 0
            {
                break;
            }
            out.extend_from_slice(&buf[..got as usize]);
        }
        if !(200..300).contains(&code) {
            let reason = String::from_utf8_lossy(&out)
                .chars()
                .take(200)
                .collect::<String>();
            return Err(HttpError {
                code: code as u16,
                msg: reason,
            });
        }
        Ok(out)
    }
}

fn ask(method: &str, url: &str, kind: &str, body: Vec<u8>) -> Result<Value, HttpError> {
    http(method, url, Some((kind, body))).map(|b| serde_json::from_slice(&b).unwrap_or(Value::Null))
}

/// 같은 퀘스트는 한 줄로 모은다: 칸, 의뢰소, 이름, 번호, 본 횟수
pub fn pack(lines: &[Line]) -> String {
    let mut m: BTreeMap<[&str; 4], usize> = BTreeMap::new();
    for l in lines {
        *m.entry([&l.of, &l.office, &l.name, &l.ids]).or_default() += 1;
    }
    m.iter().map(|(k, n)| format!("{}\t{n}\n", k.join("\t"))).collect()
}

/// (익명 번호, 토큰)
fn login() -> Result<(String, String), HttpError> {
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    if let Ok(r) = std::fs::read_to_string(beside(KEY)) {
        let r: String = r.trim().chars().filter(|c| c.is_ascii_alphanumeric() || "-_.~".contains(*c)).collect();
        let url = format!("https://securetoken.googleapis.com/v1/token?key={AK}");
        match ask("POST", &url, "application/x-www-form-urlencoded", format!("grant_type=refresh_token&refresh_token={r}").into_bytes()) {
            Ok(v) => return Ok((s(&v, "user_id"), s(&v, "id_token"))),
            Err(e) if e.code == 0 => return Err(e),
            Err(_) => {}
        }
    }
    let v = ask("POST", &format!("https://identitytoolkit.googleapis.com/v1/accounts:signUp?key={AK}"), "application/json", br#"{"returnSecureToken":true}"#.to_vec())?;
    let _ = std::fs::write(beside(KEY), s(&v, "refreshToken"));
    Ok((s(&v, "localId"), s(&v, "idToken")))
}

/// 보내고 퀘스트 수를 돌려준다. 기록이 없으면 0
pub fn put(lines: &[Line]) -> Result<usize, HttpError> {
    let text = pack(lines);
    let n = text.lines().count();
    if n == 0 {
        return Ok(0);
    }
    let r = login().and_then(|(uid, tok)| {
        let body = json!({ "at": { ".sv": "timestamp" }, "v": text });
        ask("PUT", &format!("{DB}/questScan/{uid}.json?auth={tok}&print=silent"), "application/json; charset=utf-8", body.to_string().into_bytes())
    });
    match &r {
        Ok(_) => super::log(&format!("[전송] 퀘스트 {n}개")),
        Err(e) => super::log(&format!("[전송 못 함] {} {}", e.code, e.msg)),
    }
    r.map(|_| n)
}

/// 보내고 결과를 알려 줄 글을 돌려준다
pub fn send(lines: &[Line]) -> String {
    match put(lines) {
        Ok(0) => "보낼 기록이 아직 없어요".into(),
        Ok(n) => {
            format!("서버로 보냈어요 (퀘스트 {n}개)")
        }
        Err(e) => {
            match e.code {
                0 => "인터넷에 연결하지 못했어요".into(),
                401 | 403 => "서버가 받지 않았어요 (받을 자리가 없음)".into(),
                c => format!("보내지 못했어요 (오류 {c})"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_the_same_quest_once() {
        let l = |of: &str, name: &str| Line { time: "t".into(), of: of.into(), office: "마르세이유 모험가조합".into(), name: name.into(), ids: "q1".into() };
        assert_eq!(pack(&[l("인도", "가"), l("인도", "나"), l("인도", "가")]), "인도\t마르세이유 모험가조합\t가\tq1\t2\n인도\t마르세이유 모험가조합\t나\tq1\t1\n");
    }
}
