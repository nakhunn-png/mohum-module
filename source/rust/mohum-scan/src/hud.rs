//! 게임 옆 안내(HUD): 발견물 창 오른쪽, 고른 줄 높이에 '로스킬레 대성당 - 발견' 을 띄운다.
//! 모양은 모듈(modside/src/hud.rs)의 무역상인 '재고 n틱' HUD 와 같다: 금색 테두리 2px + 남색 바탕, 같은 색·투명도·여백.
//! 클릭은 통과하고 초점을 뺏지 않는 우리 창일 뿐, 게임에는 아무것도 하지 않는다. 읽는 칸(목록·설명문)은 가리지 않는다.
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("MohumScanHud");
const FG: u32 = 0xfff4dc;
const BG: u32 = 0x10202d;
const EDGE_HI: u32 = 0xc9973a;
const GOLD: u32 = 0xf2c14e;
const ALPHA: f64 = 0.95;
const NAME_PT: f64 = 16.5;
const TAIL_PT: f64 = 12.0;

fn rgb(c: u32) -> COLORREF {
    COLORREF(((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff))
}

/// 포인트 → 픽셀 (100% 배율 = 96dpi)
fn pt(size: f64, scale: f64) -> i32 {
    (size * 96.0 * scale / 72.0).round() as i32
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Show {
    pub name: String,
    pub tail: String,
    /// 발견물 창 오른쪽 자리와, 거기 들어갈 데가 없을 때(화면 밖) 오른쪽 끝을 맞출 왼쪽 자리 (화면 좌표)
    pub right: i32,
    pub left: i32,
    pub cy: i32,
    pub scale: f64,
}

static NOW: Mutex<Option<Show>> = Mutex::new(None);
static HUD: AtomicIsize = AtomicIsize::new(0);
const WM_SHOW: u32 = WM_APP + 2;

fn font(px: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -px, 0, 0, 0, FW_BOLD.0 as i32, 0, 0, 0,
            DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, ANTIALIASED_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32, w!("Malgun Gothic"),
        )
    }
}

fn text_size(dc: HDC, f: HFONT, t: &str) -> (i32, i32) {
    let t: Vec<u16> = t.encode_utf16().collect();
    let mut s = SIZE::default();
    unsafe {
        let old = SelectObject(dc, f);
        let _ = GetTextExtentPoint32W(dc, &t, &mut s);
        SelectObject(dc, old);
    }
    (s.cx, s.cy)
}

/// 글자 배치 (모듈 tick_layout 과 같은 방법): draw 마다 (글자, 글꼴, 색, x, 아래 y), 창 크기를 돌려준다
fn layout(dc: HDC, s: &Show, mut draw: impl FnMut(&str, HFONT, u32, i32, i32)) -> (i32, i32) {
    let tail = if s.name.is_empty() || s.tail.is_empty() { s.tail.clone() } else { format!("- {}", s.tail) };
    let parts: Vec<(&str, f64, u32)> = [(s.name.as_str(), NAME_PT, GOLD), (tail.as_str(), TAIL_PT, FG)].into_iter().filter(|p| !p.0.is_empty()).collect();
    let fonts: Vec<HFONT> = parts.iter().map(|p| font(pt(p.1, s.scale))).collect();
    let sizes: Vec<(i32, i32)> = parts.iter().zip(&fonts).map(|(p, f)| text_size(dc, *f, p.0)).collect();
    let (padx, pady, gap) = (pt(10.0, s.scale), pt(3.75, s.scale), pt(5.25, s.scale));
    let hmax = sizes.iter().map(|s| s.1).max().unwrap_or(0);
    let mut x = padx;
    for (i, (p, f)) in parts.iter().zip(&fonts).enumerate() {
        let drop = ((hmax - sizes[i].1) as f64 * 0.8) as i32;
        draw(p.0, *f, p.2, x, pady + drop + sizes[i].1);
        x += sizes[i].0 + if i + 1 < parts.len() { gap } else { 0 };
    }
    for f in fonts {
        let _ = unsafe { DeleteObject(f) };
    }
    (x + padx, hmax + pady * 2)
}

fn size(dc: HDC, s: &Show) -> (i32, i32) {
    layout(dc, s, |_, _, _, _, _| {})
}

fn draw(dc: HDC, w: i32, h: i32, s: &Show) {
    let b = (2.0 * s.scale).ceil() as i32;
    unsafe {
        for (r, c) in [(RECT { left: 0, top: 0, right: w, bottom: h }, EDGE_HI), (RECT { left: b, top: b, right: w - b, bottom: h - b }, BG)] {
            let br = CreateSolidBrush(rgb(c));
            FillRect(dc, &r, br);
            let _ = DeleteObject(br);
        }
        SetBkMode(dc, TRANSPARENT);
        layout(dc, s, |t, f, c, x, bottom| {
            let old = SelectObject(dc, f);
            SetTextColor(dc, rgb(c));
            let mut v: Vec<u16> = t.encode_utf16().collect();
            let mut r = RECT { left: x, top: 0, right: x + 2000, bottom };
            DrawTextW(dc, &mut v, &mut r, DT_SINGLELINE | DT_BOTTOM | DT_NOPREFIX | DT_NOCLIP);
            SelectObject(dc, old);
        });
    }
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
        let (w, hh) = size(dc, &s);
        ReleaseDC(h, dc);
        let edge = GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let x = if s.right + w <= edge { s.right } else { s.left - w };
        let _ = SetWindowPos(h, HWND_TOPMOST, x, s.cy - hh / 2, w, hh, SWP_NOACTIVATE | SWP_SHOWWINDOW);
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
            if let Some(s) = NOW.lock().unwrap().clone() {
                // 깜빡이지 않게 메모리에 그려서 옮긴다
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
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), (ALPHA * 255.0).round() as u8, LWA_ALPHA);
            HUD.store(h.0 as isize, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 사용자가 보내 준 원본 화면과 크기가 같은지 (240×40). HUD_OUT 을 주면 그림도 남긴다
    #[test]
    fn same_size_as_original() {
        let s = Show { name: "로스킬레 대성당".into(), tail: "발견".into(), scale: 1.0, ..Default::default() };
        unsafe {
            let dc = CreateCompatibleDC(None);
            let (w, h) = size(dc, &s);
            println!("HUD {w}x{h}");
            if let Ok(out) = std::env::var("HUD_OUT") {
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
                let mut bits = std::ptr::null_mut();
                let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
                SelectObject(dc, bmp);
                draw(dc, w, h, &s);
                let _ = GdiFlush();
                let px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
                let im = recog::Rgb::new(w as usize, h as usize, px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect());
                recog::pngio::save_rgb(std::path::Path::new(&out), &im).unwrap();
            }
            assert!((w - 240).abs() <= 3 && (h - 40).abs() <= 1, "{w}x{h}");
        }
    }
}
