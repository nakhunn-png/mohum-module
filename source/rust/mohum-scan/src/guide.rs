//! 월드 아틀라스 안내(HUD): 「입항허가」 창 왼쪽에 지역 목록, 오른쪽에 할 일과 마우스 휠 그림, 펼친 지역 목록에서 다음 지역 줄을 두르는 테두리.
//! hud.rs 와 같은 금색 테두리·남색 바탕이고, 클릭은 통과한다. 앞의 두 장은 창 바깥에, 테두리는 화면 복사에도 찍히므로 글자로 치지 않는 색으로 글자 칸 바깥에 긋는다.
use recog::Rgb;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("MohumScanGuide");
const WM_SHOW: u32 = WM_APP + 3;
const BG: u32 = 0x10202d;
const EDGE: u32 = 0xc9973a;
/// 테두리 색: atlas::ink 가 글자로 보지 않게 초록·파랑이 190 보다 넉넉히 어둡다
pub const FRAME: [u8; 3] = [255, 160, 30];
/// 클릭해야 하는 줄의 네모 (2026-12-24 사용자)
pub const RED: [u8; 3] = [255, 40, 40];

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Mark {
    Title,
    Done,
    Now,
    Gap,
    Part,
    /// 크고 빨간 경고
    Warn,
    #[default]
    Todo,
}

impl Mark {
    fn color(self) -> u32 {
        match self {
            Mark::Title => 0xfff4dc,
            Mark::Done => 0x7fd18b,
            Mark::Now => 0xf2c14e,
            Mark::Gap => 0xff8f6b,
            Mark::Part => 0x8fc4ee,
            Mark::Warn => 0xff4646,
            Mark::Todo => 0xb9c3cb,
        }
    }

    fn sign(self) -> &'static str {
        match self {
            Mark::Title | Mark::Warn => "",
            Mark::Done => "●",
            Mark::Now => "▶",
            Mark::Gap => "!",
            Mark::Part => "◐",
            Mark::Todo => "○",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Side {
    #[default]
    Left,
    Right,
    /// x 가 창의 가운데
    Center,
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Row {
    mark: Mark,
    sign: bool,
    name: String,
    tail: String,
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Panel {
    pub side: Side,
    pub rows: Vec<Row>,
    /// 휠 그림: true 아래로, false 위로
    pub wheel: Option<bool>,
    /// 창에 붙는 쪽의 x 와 위 y (화면 좌표)
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    /// 글 대신 속이 빈 테두리: 바깥 폭·높이·선 굵기 (화면 점)
    pub frame: Option<(i32, i32, i32)>,
    /// 테두리 안에 따로 그릴 빨간 네모들의 위·아래. 비었으면 테두리 하나
    pub boxes: Vec<(i32, i32)>,
}

impl Panel {
    pub fn title(&mut self, t: &str) {
        self.text(Mark::Title, t);
    }

    pub fn text(&mut self, mark: Mark, t: &str) {
        self.rows.push(Row { mark, name: t.into(), ..Default::default() });
    }

    pub fn row(&mut self, mark: Mark, name: &str, tail: &str) {
        self.rows.push(Row { mark, sign: true, name: name.into(), tail: tail.into() });
    }
}

/// 왼쪽, 오른쪽, 테두리, 경고, 알림
static NOW: Mutex<[Option<Panel>; 5]> = Mutex::new([None, None, None, None, None]);
static WINS: [AtomicIsize; 5] = [const { AtomicIsize::new(0) }; 5];

fn seg(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (d, q) = ((b.0 - a.0, b.1 - a.1), (p.0 - a.0, p.1 - a.1));
    let t = ((q.0 * d.0 + q.1 * d.1) / (d.0 * d.0 + d.1 * d.1)).clamp(0.0, 1.0);
    (q.0 - d.0 * t).hypot(q.1 - d.1 * t)
}

/// 휠 그림의 한 점 (가로 72 × 세로 84 안의 좌표) → 색과 진하기. 마우스 테두리·휠, 그 옆에 도는 쪽 화살표
fn wheel(x: f64, y: f64, down: bool) -> Option<(u32, f64)> {
    let y = if down { y } else { 84.0 - y };
    let aa = |d: f64| (0.5 - d).clamp(0.0, 1.0);
    // 마우스는 뒤집지 않는다
    let my = if down { y } else { 84.0 - y };
    let body = {
        let q = ((x - 25.0).abs() - 21.0 + 21.0, (my - 42.0).abs() - 38.0 + 21.0);
        q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0) - 21.0
    };
    let arrow = [((61.0, 12.0), (61.0, 70.0)), ((61.0, 71.0), (52.0, 60.0)), ((61.0, 71.0), (70.0, 60.0))].iter().map(|s| seg((x, y), s.0, s.1)).fold(f64::MAX, f64::min) - 2.2;
    let roll = seg((x, my), (25.0, 20.0), (25.0, 32.0)) - 4.5;
    let split = if my < 44.0 && body < 0.0 { ((my - 42.0).abs() - 0.8).min(f64::MAX) } else { f64::MAX };
    [(Mark::Now.color(), aa(arrow)), (Mark::Now.color(), aa(roll)), (Mark::Title.color(), aa(body.abs() - 1.5).max(aa(split)))].into_iter().find(|c| c.1 > 0.0)
}

fn rgb(c: u32) -> COLORREF {
    COLORREF(((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff))
}

fn font(px: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -px, 0, 0, 0, FW_BOLD.0 as i32, 0, 0, 0,
            DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, ANTIALIASED_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32, w!("Malgun Gothic"),
        )
    }
}

/// 그림 한 장 (배율 s)
pub fn image(p: &Panel, s: f64) -> Rgb {
    if let Some((w, h, _)) = p.frame {
        let c = if p.boxes.is_empty() { FRAME } else { RED };
        return Rgb::new(w as usize, h as usize, c.repeat((w * h) as usize));
    }
    let px = |v: f64| (v * s).round() as i32;
    let edge = (2.0 * s).ceil() as i32;
    unsafe {
        let dc = CreateCompatibleDC(None);
        let (big, small, huge) = (font(px(18.0)), font(px(15.0)), font(px(30.0)));
        let width = |f: HFONT, t: &str| {
            let (t, mut z) = (t.encode_utf16().collect::<Vec<u16>>(), SIZE::default());
            let old = SelectObject(dc, f);
            let _ = GetTextExtentPoint32W(dc, &t, &mut z);
            SelectObject(dc, old);
            z.cx
        };
        let of = |r: &Row| match r.mark {
            Mark::Title => (big, px(28.0)),
            Mark::Warn => (huge, px(48.0)),
            _ => (small, px(21.0)),
        };
        let line = if p.rows.iter().any(|r| r.mark == Mark::Warn) { Mark::Warn.color() } else { EDGE };
        let (padx, pady, sign, gap) = (px(13.0), px(8.0), px(20.0), px(14.0));
        let icon = if p.wheel.is_some() { px(84.0) } else { 0 };
        let inner = p.rows.iter().map(|r| width(of(r).0, &r.name) + if r.sign { sign } else { 0 } + if r.tail.is_empty() { 0 } else { gap + width(small, &r.tail) }).max().unwrap_or(0);
        let w = icon + inner + padx * 2;
        let body: i32 = p.rows.iter().map(|r| of(r).1).sum();
        let h = body.max(if icon > 0 { px(84.0) } else { 0 }) + pady * 2;
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else { return Rgb::new(1, 1, vec![0; 3]) };
        let old = SelectObject(dc, bmp);
        for (r, c) in [(RECT { left: 0, top: 0, right: w, bottom: h }, line), (RECT { left: edge, top: edge, right: w - edge, bottom: h - edge }, BG)] {
            let b = CreateSolidBrush(rgb(c));
            FillRect(dc, &r, b);
            let _ = DeleteObject(b);
        }
        SetBkMode(dc, TRANSPARENT);
        let mut y = (h - body) / 2;
        for r in &p.rows {
            let (f, rh) = of(r);
            let put = |f: HFONT, t: &str, x: i32, right: bool| {
                let was = SelectObject(dc, f);
                SetTextColor(dc, rgb(r.mark.color()));
                let mut v: Vec<u16> = t.encode_utf16().collect();
                let mut q = RECT { left: x, top: y, right: w - padx, bottom: y + rh };
                DrawTextW(dc, &mut v, &mut q, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_NOCLIP | if right { DT_RIGHT } else { DT_LEFT });
                SelectObject(dc, was);
            };
            let x = padx + icon;
            if r.sign {
                put(small, r.mark.sign(), x, false);
            }
            put(f, &r.name, x + if r.sign { sign } else { 0 }, false);
            if !r.tail.is_empty() {
                put(small, &r.tail, x, true);
            }
            y += rh;
        }
        let _ = GdiFlush();
        let src = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
        let mut im = Rgb::new(w as usize, h as usize, src.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect());
        if let Some(down) = p.wheel {
            let (x0, y0) = (padx, (h - px(84.0)) / 2);
            for y in 0..px(84.0) {
                for x in 0..px(74.0) {
                    if let Some((c, a)) = wheel((x as f64 + 0.5) / s, (y as f64 + 0.5) / s, down) {
                        let i = ((y0 + y) * w + x0 + x) as usize * 3;
                        for (k, v) in [c >> 16, c >> 8, c].into_iter().enumerate() {
                            im.data[i + k] = (im.data[i + k] as f64 * (1.0 - a) + (v & 0xff) as f64 * a) as u8;
                        }
                    }
                }
            }
        }
        SelectObject(dc, old);
        for o in [HGDIOBJ::from(bmp), big.into(), small.into(), huge.into()] {
            let _ = DeleteObject(o);
        }
        let _ = DeleteDC(dc);
        im
    }
}

/// 띄울 안내(왼쪽, 오른쪽, 테두리)를 바꾼다 (None = 숨김). 아무 스레드에서나
pub fn set(s: [Option<Panel>; 3]) {
    let mut g = NOW.lock().unwrap();
    if g[..3] != s {
        g[..3].clone_from_slice(&s);
        drop(g);
        for w in &WINS[..3] {
            let _ = unsafe { PostMessageW(capture::hwnd(w.load(Ordering::SeqCst)), WM_SHOW, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// 게임 화면 위쪽 가운데의 크고 빨간 경고 (2026-12-26 사용자). 다른 안내와 따로 뜬다
pub fn warn(s: Option<Panel>) {
    put(3, s);
}

/// 고속 스캔이 저절로 꺼졌다는 알림. 읽기가 멈춘 뒤에도 남아 있어야 해서 따로 뜬다
#[allow(dead_code)]
pub fn notice(s: Option<Panel>) {
    put(4, s);
}

fn put(k: usize, s: Option<Panel>) {
    let mut g = NOW.lock().unwrap();
    if g[k] != s {
        g[k] = s;
        drop(g);
        let _ = unsafe { PostMessageW(capture::hwnd(WINS[k].load(Ordering::SeqCst)), WM_SHOW, WPARAM(0), LPARAM(0)) };
    }
}

/// 테두리만 숨긴다
pub fn unframe() {
    let [a, b, c, ..] = NOW.lock().unwrap().clone();
    let mut s = [a, b, c];
    if s[2].take().is_some() {
        set(s);
    }
}

fn mine(h: HWND) -> Option<Panel> {
    let g = NOW.lock().unwrap();
    g[WINS.iter().position(|w| w.load(Ordering::SeqCst) == h.0 as isize)?].clone()
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SHOW => unsafe {
            match mine(h) {
                None => {
                    let _ = ShowWindow(h, SW_HIDE);
                }
                Some(p) => {
                    let im = image(&p, p.scale);
                    let (w, hh) = (im.w as i32, im.h as i32);
                    if let Some((_, _, t)) = p.frame {
                        let all = CreateRectRgn(0, 0, 0, 0);
                        for (a, b) in if p.boxes.is_empty() { vec![(0, hh)] } else { p.boxes.clone() } {
                            let (ring, hole) = (CreateRectRgn(0, a, w, b), CreateRectRgn(t, a + t, w - t, b - t));
                            CombineRgn(ring, ring, hole, RGN_DIFF);
                            CombineRgn(all, all, ring, RGN_OR);
                            let _ = DeleteObject(hole);
                            let _ = DeleteObject(ring);
                        }
                        SetWindowRgn(h, all, true); // all 은 이제 창의 것
                    }
                    let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
                    let right = left + GetSystemMetrics(SM_CXVIRTUALSCREEN);
                    let x = match p.side {
                        Side::Left => p.x - w,
                        Side::Right => p.x,
                        Side::Center => p.x - w / 2,
                    };
                    let _ = SetWindowPos(h, HWND_TOPMOST, x.min(right - w).max(left), p.y, w, hh, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                    let _ = InvalidateRect(h, None, false);
                    let _ = UpdateWindow(h);
                }
            }
        },
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            if let Some(p) = mine(h) {
                let im = image(&p, p.scale);
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: im.w as i32, biHeight: -(im.h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() };
                let px: Vec<u8> = im.data.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0], 0]).collect();
                SetDIBitsToDevice(dc, 0, 0, im.w as u32, im.h as u32, 0, 0, 0, im.h as u32, px.as_ptr() as *const _, &bi, DIB_RGB_COLORS);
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
        for slot in &WINS {
            if let Ok(h) = CreateWindowExW(ex, CLASS, w!(""), WS_POPUP, 0, 0, 1, 1, None, None, inst, None) {
                let _ = SetLayeredWindowAttributes(h, COLORREF(0), 242, LWA_ALPHA);
                slot.store(h.0 as isize, Ordering::SeqCst);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 빨간 경고 창: 다른 안내를 지워도 남고, warn(None) 으로만 사라진다 (화면 밖 위쪽에 띄워서 본다)
    #[test]
    fn warning_stays_by_itself() {
        create();
        let h = capture::hwnd(WINS[3].load(Ordering::SeqCst));
        let look = || unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            (IsWindowVisible(h).as_bool(), (r.left + r.right) / 2, r.top)
        };
        let mut p = Panel { side: Side::Center, x: 700, y: -4000, scale: 1.0, ..Default::default() };
        p.text(Mark::Warn, "먼저");
        warn(Some(p.clone()));
        let v = look();
        assert!(v.0 && (v.1 - 700).abs() <= 1 && v.2 == -4000, "{v:?}");
        set([Some(Panel { y: -4000, ..p.clone() }), None, None]);
        set(Default::default());
        unframe();
        assert!(look().0);
        warn(None);
        assert!(!look().0);
    }
}
