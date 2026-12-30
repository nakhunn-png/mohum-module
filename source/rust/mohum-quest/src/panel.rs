//! 게임 위 안내(HUD): '목적지 : 동아프리카', '퀘스트 3개 인식' 과 읽은 퀘스트 이름들. 클릭은 통과하고 초점을 뺏지 않는다.
//! 색과 테두리는 스캐너의 HUD 와 같다. 퀘스트 창 오른쪽에 두어 읽는 칸을 가리지 않는다
use super::read::Info;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("MohumQuestHud");
const WM_SHOW: u32 = WM_APP + 2;
const FG: u32 = 0xfff4dc;
const DIM: u32 = 0xa9b8c2;
const BG: u32 = 0x10202d;
const EDGE: u32 = 0xc9973a;
const GOLD: u32 = 0xf2c14e;
const RED: u32 = 0xff8a7a;

/// 보여 줄 내용
#[derive(Clone, PartialEq, Default, Debug)]
pub struct View {
    /// 없으면 '아직 없음'
    pub dest: Option<&'static str>,
    /// (두루마리 번호, 이름)
    pub quests: Vec<(usize, String)>,
    /// 못 읽었거나 적지 않을 때의 까닭
    pub note: String,
    /// 고른 퀘스트의 선행·후행·발견물·도착지 (모듈과 통합 스캐너)
    pub info: Option<Info>,
    /// 목적지별 알선으로 연 창이 아님: 위의 info 만 보인다 (2026-12-28 사용자)
    pub plain: bool,
    /// 목적지별 알선으로 연 창인데 목적지를 모름 (2026-12-28 사용자)
    pub lost: bool,
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Show {
    pub view: View,
    /// 퀘스트 창의 오른쪽과 왼쪽 끝, 위 끝 (화면 좌표)
    pub right: i32,
    pub left: i32,
    pub top: i32,
    pub scale: f64,
}

static NOW: Mutex<Option<Show>> = Mutex::new(None);
static HUD: AtomicIsize = AtomicIsize::new(0);

impl View {
    /// (글자, 크기 pt, 색)
    pub fn lines(&self) -> Vec<(String, f64, u32)> {
        let info = self.info.iter().flat_map(|i| {
            let yes = |n: &str, b: Option<bool>| match b {
                Some(true) => (format!("{n} : 있음"), 12.0, GOLD),
                Some(false) => (format!("{n} : 없음"), 12.0, DIM),
                None => (format!("{n} : 확인 안 됨"), 12.0, DIM),
            };
            [yes("선행", i.pre), yes("후행", i.post), yes("발견물", i.disc), (format!("도착지 : {}", i.to.unwrap_or("확인 안 됨")), 12.0, FG)]
        });
        let mut v = if self.lost { vec![("목적지가 인식되지 않았습니다.".into(), 14.0, RED)] } else if self.plain { vec![] } else { vec![
            (format!("목적지 : {}", self.dest.unwrap_or("아직 없음")), 14.0, if self.dest.is_some() { GOLD } else { DIM }),
            (format!("퀘스트 {}개 인식", self.quests.len()), 12.0, FG),
        ] };
        v.extend(info);
        v.extend(self.quests.iter().map(|(no, n)| (format!("{no}. {n}"), 10.0, DIM)));
        if !self.note.is_empty() {
            v.push((self.note.clone(), 10.0, RED));
        }
        v
    }
}

fn rgb(c: u32) -> COLORREF {
    COLORREF(((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff))
}

fn pt(size: f64, scale: f64) -> i32 {
    (size * 96.0 * scale / 72.0).round() as i32
}

/// 글자를 그리면서(paint) 또는 재기만 하면서 창 크기를 돌려준다
fn layout(dc: HDC, s: &Show, paint: bool) -> (i32, i32) {
    let (px, py, gap) = (pt(9.0, s.scale), pt(6.0, s.scale), pt(1.5, s.scale));
    let (mut w, mut y) = (0, py);
    for (t, size, color) in s.view.lines() {
        let t: Vec<u16> = t.encode_utf16().collect();
        unsafe {
            let f = CreateFontW(
                -pt(size, s.scale), 0, 0, 0, FW_BOLD.0 as i32, 0, 0, 0,
                DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, ANTIALIASED_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32, w!("Malgun Gothic"),
            );
            let old = SelectObject(dc, f);
            let mut z = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &t, &mut z);
            if paint {
                SetTextColor(dc, rgb(color));
                let _ = TextOutW(dc, px, y, &t);
            }
            SelectObject(dc, old);
            let _ = DeleteObject(f);
            w = w.max(z.cx);
            y += z.cy + gap;
        }
    }
    (w + px * 2, y - gap + py)
}

fn draw(dc: HDC, w: i32, h: i32, s: &Show) {
    let b = (2.0 * s.scale).ceil() as i32;
    unsafe {
        for (r, c) in [(RECT { left: 0, top: 0, right: w, bottom: h }, EDGE), (RECT { left: b, top: b, right: w - b, bottom: h - b }, BG)] {
            let br = CreateSolidBrush(rgb(c));
            FillRect(dc, &r, br);
            let _ = DeleteObject(br);
        }
        SetBkMode(dc, TRANSPARENT);
    }
    layout(dc, s, true);
}

/// 무엇을 띄울지 바꾼다 (None = 숨김). 아무 스레드에서나
pub fn set(s: Option<Show>) {
    let mut g = NOW.lock().unwrap();
    if *g != s {
        *g = s;
        drop(g);
        let _ = unsafe { PostMessageW(capture::hwnd(HUD.load(Ordering::SeqCst)), WM_SHOW, WPARAM(0), LPARAM(0)) };
    }
}

fn place(h: HWND) {
    let s = NOW.lock().unwrap().clone();
    unsafe {
        let Some(s) = s else {
            let _ = ShowWindow(h, SW_HIDE);
            return;
        };
        let dc = GetDC(h);
        let (w, hh) = layout(dc, &s, false);
        ReleaseDC(h, dc);
        let min = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let max = min + GetSystemMetrics(SM_CXVIRTUALSCREEN);
        // 오른쪽 → 왼쪽 → 둘 다 좁으면 화면 오른쪽 끝
        let x = if s.right + w <= max { s.right } else if s.left - w >= min { s.left - w } else { max - w };
        let _ = SetWindowPos(h, HWND_TOPMOST, x, s.top, w, hh, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = InvalidateRect(h, None, false);
        let _ = UpdateWindow(h);
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SHOW => place(h),
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let mut r = RECT::default();
            let _ = GetClientRect(h, &mut r);
            let s = NOW.lock().unwrap().clone();
            if let Some(s) = s {
                let m = CreateCompatibleDC(dc);
                let bmp = CreateCompatibleBitmap(dc, r.right.max(1), r.bottom.max(1));
                let old = SelectObject(m, bmp);
                draw(m, r.right, r.bottom, &s);
                let _ = BitBlt(dc, 0, 0, r.right, r.bottom, m, 0, 0, SRCCOPY);
                SelectObject(m, old);
                let _ = DeleteObject(bmp);
                let _ = DeleteDC(m);
            }
            let _ = EndPaint(h, &ps);
        },
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    LRESULT(0)
}

/// 메시지를 돌리는 스레드에서 한 번
pub fn create() {
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&wc);
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        if let Ok(h) = CreateWindowExW(ex, CLASS, w!(""), WS_POPUP, 0, 0, 1, 1, None, None, inst, None) {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 242, LWA_ALPHA);
            HUD.store(h.0 as isize, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 그려 본다. PANEL_OUT 폴더를 주면 그림으로 남긴다
    #[test]
    fn draws() {
        let all = [
            View::default(),
            View { dest: Some("동아프리카"), ..Default::default() },
            View { dest: Some("동아프리카"), quests: vec![(1, "공작 목장 계획".into()), (2, "귀한 공예기법".into()), (6, "이슬람의 영웅".into())], note: "7번 이름을 못 읽었어요".into(), ..Default::default() },
            View { info: Some(Info { pre: Some(true), post: Some(false), disc: Some(true), to: Some("크레타섬 내륙") }), plain: true, ..Default::default() },
            View { info: Some(Info { pre: Some(true), post: Some(false), disc: None, to: Some("마야 저지대") }), lost: true, ..Default::default() },
            View { dest: Some("동아프리카"), quests: vec![(6, "공작 목장 계획".into())], info: Some(Info { pre: Some(false), post: Some(true), disc: Some(false), to: Some("캘리컷") }), ..Default::default() },
        ];
        for (i, view) in all.into_iter().enumerate() {
            let s = Show { view, scale: 1.0, ..Default::default() };
            unsafe {
                let dc = CreateCompatibleDC(None);
                let (w, h) = layout(dc, &s, false);
                assert!(w > 100 && h > 40, "{w}x{h}");
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
                let mut bits = std::ptr::null_mut();
                let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
                SelectObject(dc, bmp);
                draw(dc, w, h, &s);
                let _ = GdiFlush();
                let px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
                let im = recog::Rgb::new(w as usize, h as usize, px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect());
                if let Ok(d) = std::env::var("PANEL_OUT") {
                    recog::pngio::save_rgb(&std::path::Path::new(&d).join(format!("hud{i}.png")), &im).unwrap();
                }
            }
        }
    }
}
