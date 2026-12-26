//! 화면에서 필요한 칸만 빠르게 복사한다 (GDI). 게임 프로세스에는 아무것도 하지 않는다: 모니터에 보이는 그대로만 읽어서, 게임이 맨 앞 창일 때만 쓴다
use capture::Hwnd;
use recog::Rgb;
use std::ffi::c_void;
use windows::Win32::Graphics::Gdi::*;

pub struct Grab {
    dc: HDC,
    bmp: HBITMAP,
    bits: *mut u8,
    size: (i32, i32),
}

impl Grab {
    pub fn new() -> Self {
        Grab { dc: unsafe { CreateCompatibleDC(None) }, bmp: HBITMAP::default(), bits: std::ptr::null_mut(), size: (0, 0) }
    }

    /// 화면 좌표 (x, y) 에서 w×h
    pub fn screen(&mut self, x: i32, y: i32, w: i32, h: i32) -> Option<Rgb> {
        if w <= 0 || h <= 0 {
            return None;
        }
        unsafe {
            if self.size != (w, h) {
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                bi.bmiHeader.biWidth = w;
                bi.bmiHeader.biHeight = -h;
                bi.bmiHeader.biPlanes = 1;
                bi.bmiHeader.biBitCount = 32;
                bi.bmiHeader.biCompression = BI_RGB.0;
                let mut bits: *mut c_void = std::ptr::null_mut();
                let bmp = CreateDIBSection(self.dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
                SelectObject(self.dc, bmp);
                if !self.bmp.is_invalid() {
                    let _ = DeleteObject(self.bmp);
                }
                (self.bmp, self.bits, self.size) = (bmp, bits as *mut u8, (w, h));
            }
            let s = GetDC(None);
            let r = BitBlt(self.dc, 0, 0, w, h, s, x, y, SRCCOPY);
            ReleaseDC(None, s);
            r.ok()?;
            let _ = GdiFlush();
            let px = std::slice::from_raw_parts(self.bits, (w * h * 4) as usize);
            Some(Rgb::new(w as usize, h as usize, {
                let mut d = vec![0u8; (w * h * 3) as usize];
                for (o, p) in d.chunks_exact_mut(3).zip(px.chunks_exact(4)) {
                    o.copy_from_slice(&[p[2], p[1], p[0]]);
                }
                d
            }))
        }
    }

    /// 게임 화면 안쪽의 칸 (x0, y0, x1, y1), 배율 100% 로 친 좌표. None 이면 전체.
    /// 디스플레이 배율로 늘어나 보이는 창은 원래 크기로 줄여서 돌려준다
    pub fn client(&mut self, h: Hwnd, part: Option<(i64, i64, i64, i64)>) -> Option<Rgb> {
        let (l, t, r, b) = capture::client_rect_screen(h);
        let s = capture::dpi_scale(h);
        let (cw, ch) = (((r - l) as f64 / s).round() as i64, ((b - t) as f64 / s).round() as i64);
        let (x0, y0, x1, y1) = part.unwrap_or((0, 0, cw, ch));
        let (x0, y0, x1, y1) = (x0.clamp(0, cw), y0.clamp(0, ch), x1.clamp(0, cw), y1.clamp(0, ch));
        if s == 1.0 {
            return self.screen(l + x0 as i32, t + y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32);
        }
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        // 화면 배율로 늘어난 창: 둘레까지 넉넉히 복사해, 창 전체를 줄인 것과 같은 자리로 줄인다
        let (w, h) = (r - l, b - t);
        let (a0, b0) = ((x0 as f64 * s) as i32 - 6, (y0 as f64 * s) as i32 - 6);
        let (a1, b1) = ((x1 as f64 * s).ceil() as i32 + 6, (y1 as f64 * s).ceil() as i32 + 6);
        let (a0, b0, a1, b1) = (a0.clamp(0, w), b0.clamp(0, h), a1.clamp(0, w), b1.clamp(0, h));
        let g = self.screen(l + a0, t + b0, a1 - a0, b1 - b0)?;
        Some(capture::resize_window(&g, (w as usize, h as usize), (a0 as usize, b0 as usize), (cw as usize, ch as usize), (x0 as usize, y0 as usize, x1 as usize, y1 as usize)))
    }
}

impl Drop for Grab {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bmp);
        }
    }
}
