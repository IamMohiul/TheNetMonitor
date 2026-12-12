//! The taskbar widget: a small native window next to the clock that shows the
//! download and upload speed, with a hover card for this month's usage and
//! the apps online right now.
//!
//! It is drawn with Direct2D into a per-pixel-alpha layered window, so it can
//! be translucent and costs almost nothing compared with a web view.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;

use netmon_core::format::{bytes, speed};
use netmon_core::model::{LiveSnapshot, PlanState, Rate, Source};
use parking_lot::Mutex;
use windows::core::{w, Result, PCWSTR};
use windows_numerics::Vector2;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_HOVER, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::settings::{parse_color, taskbar_is_light, GraphStyle, UiSettings};

const WM_APP_UPDATE: u32 = WM_APP + 1;
const WM_MOUSEHOVER: u32 = 0x02A1;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_APP_SETTINGS: u32 = WM_APP + 2;
const TIMER_HOUSEKEEPING: usize = 1;
const HISTORY: usize = 60;

const MENU_OPEN: usize = 1;
const MENU_APPS: usize = 2;
const MENU_CLICK_THROUGH: usize = 3;
const MENU_RESET_POS: usize = 4;
const MENU_HIDE: usize = 5;
const MENU_QUIT: usize = 6;

#[derive(Debug, Clone)]
pub enum WidgetCmd {
    /// Open the main window, optionally on a page ("apps", "history", ...).
    OpenMain(Option<&'static str>),
    ToggleClickThrough,
    ResetPosition,
    Hide,
    Moved(i32, i32),
    Quit,
}

pub type CmdHandler = Arc<dyn Fn(WidgetCmd) + Send + Sync>;

struct Model {
    live: LiveSnapshot,
    history: VecDeque<Rate>,
    settings: UiSettings,
}

#[derive(Clone)]
pub struct Widget {
    hwnd: Arc<AtomicIsize>,
    model: Arc<Mutex<Model>>,
}

impl Widget {
    pub fn start(settings: UiSettings, on_cmd: CmdHandler) -> Widget {
        let widget = Widget {
            hwnd: Arc::new(AtomicIsize::new(0)),
            model: Arc::new(Mutex::new(Model {
                live: LiveSnapshot::default(),
                history: VecDeque::with_capacity(HISTORY),
                settings,
            })),
        };
        let w = widget.clone();
        std::thread::Builder::new()
            .name("widget".into())
            .spawn(move || {
                if let Err(e) = run(w, on_cmd) {
                    eprintln!("taskbar widget failed: {e}");
                }
            })
            .expect("spawn widget thread");
        widget
    }

    fn post(&self, msg: u32) {
        let h = self.hwnd.load(Ordering::Acquire);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), msg, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn update(&self, live: &LiveSnapshot) {
        {
            let mut m = self.model.lock();
            m.live = live.clone();
            if m.history.len() >= HISTORY {
                m.history.pop_front();
            }
            m.history.push_back(live.internet);
        }
        self.post(WM_APP_UPDATE);
    }

    pub fn apply_settings(&self, s: &UiSettings) {
        self.model.lock().settings = s.clone();
        self.post(WM_APP_SETTINGS);
    }
}

// ---------------------------------------------------------------------------
// Drawing helpers
// ---------------------------------------------------------------------------

struct Gfx {
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
}

#[derive(Clone, Copy)]
struct Theme {
    light: bool,
}

impl Theme {
    fn text(&self, a: f32) -> D2D1_COLOR_F {
        if self.light {
            rgba(0.08, 0.08, 0.1, a)
        } else {
            rgba(0.97, 0.97, 0.98, a)
        }
    }
    fn background(&self, a: f32) -> D2D1_COLOR_F {
        if self.light {
            rgba(0.97, 0.97, 0.98, a)
        } else {
            rgba(0.11, 0.11, 0.13, a)
        }
    }
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn color_hex(hex: &str, a: f32) -> D2D1_COLOR_F {
    let (r, g, b) = parse_color(hex);
    rgba(r, g, b, a)
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

impl Gfx {
    fn new() -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = d2d.CreateDCRenderTarget(&props)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            Ok(Self { d2d, dw, rt })
        }
    }

    fn format(&self, size: f32, weight: DWRITE_FONT_WEIGHT, align: DWRITE_TEXT_ALIGNMENT) -> Result<IDWriteTextFormat> {
        unsafe {
            let f = self.dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            f.SetTextAlignment(align)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let sign = self.dw.CreateEllipsisTrimmingSign(&f)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            f.SetTrimming(&trimming, &sign)?;
            Ok(f)
        }
    }

    fn text_width(&self, text: &str, format: &IDWriteTextFormat) -> f32 {
        unsafe {
            let t = wide(text);
            match self.dw.CreateTextLayout(&t, format, 2000.0, 200.0) {
                Ok(layout) => {
                    let mut m = DWRITE_TEXT_METRICS::default();
                    if layout.GetMetrics(&mut m).is_ok() {
                        return m.widthIncludingTrailingWhitespace;
                    }
                    0.0
                }
                Err(_) => 0.0,
            }
        }
    }

    fn brush(&self, c: D2D1_COLOR_F) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.rt.CreateSolidColorBrush(&c, None) }
    }

    fn text(&self, s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, c: D2D1_COLOR_F) -> Result<()> {
        let b = self.brush(c)?;
        unsafe {
            self.rt.DrawText(&wide(s), f, &r, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
        Ok(())
    }

    fn fill(&self, r: D2D_RECT_F, radius: f32, c: D2D1_COLOR_F) -> Result<()> {
        let b = self.brush(c)?;
        unsafe {
            if radius > 0.0 {
                self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b);
            } else {
                self.rt.FillRectangle(&r, &b);
            }
        }
        Ok(())
    }

    /// Filled area under a series (values 0..=1), drawn inside `r`.
    fn area(&self, r: D2D_RECT_F, values: &[f32], c: D2D1_COLOR_F) -> Result<()> {
        if values.len() < 2 {
            return Ok(());
        }
        unsafe {
            let geom = self.d2d.CreatePathGeometry()?;
            let sink = geom.Open()?;
            let h = r.bottom - r.top;
            let step = (r.right - r.left) / (values.len() - 1) as f32;
            sink.BeginFigure(Vector2 { X: r.left, Y: r.bottom }, D2D1_FIGURE_BEGIN_FILLED);
            for (i, v) in values.iter().enumerate() {
                sink.AddLine(Vector2 { X: r.left + i as f32 * step, Y: r.bottom - v.clamp(0.0, 1.0) * h });
            }
            sink.AddLine(Vector2 { X: r.right, Y: r.bottom });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            let b = self.brush(c)?;
            self.rt.FillGeometry(&geom, &b, None);
        }
        Ok(())
    }

    fn bars(&self, r: D2D_RECT_F, values: &[f32], c: D2D1_COLOR_F) -> Result<()> {
        if values.is_empty() {
            return Ok(());
        }
        let slot = (r.right - r.left) / values.len() as f32;
        let bar = (slot * 0.75).max(0.75);
        let h = r.bottom - r.top;
        for (i, v) in values.iter().enumerate() {
            let x = r.left + i as f32 * slot;
            let top = r.bottom - (v.clamp(0.0, 1.0) * h).max(0.5);
            self.fill(rect(x, top, x + bar, r.bottom), 0.0, c)?;
        }
        Ok(())
    }

    /// Draws into a bitmap of `w`×`h` pixels and pushes it to the layered window.
    fn present(&self, hwnd: HWND, w: i32, h: i32, scale: f32, draw: impl FnOnce(&Gfx) -> Result<()>) -> Result<()> {
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let result = (|| -> Result<()> {
                let dib = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
                let old = SelectObject(mem, dib.into());
                let r = (|| -> Result<()> {
                    self.rt.BindDC(mem, &RECT { left: 0, top: 0, right: w, bottom: h })?;
                    self.rt.SetDpi(96.0 * scale, 96.0 * scale);
                    self.rt.BeginDraw();
                    self.rt.Clear(Some(&rgba(0.0, 0.0, 0.0, 0.0)));
                    let drawn = draw(self);
                    self.rt.EndDraw(None, None)?;
                    drawn?;
                    let size = SIZE { cx: w, cy: h };
                    let src = POINT { x: 0, y: 0 };
                    let blend = BLENDFUNCTION {
                        BlendOp: AC_SRC_OVER as u8,
                        BlendFlags: 0,
                        SourceConstantAlpha: 255,
                        AlphaFormat: AC_SRC_ALPHA as u8,
                    };
                    UpdateLayeredWindow(hwnd, Some(screen), None, Some(&size), Some(mem), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA)?;
                    Ok(())
                })();
                SelectObject(mem, old);
                let _ = DeleteObject(dib.into());
                r
            })();
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            result
        }
    }
}

// ---------------------------------------------------------------------------
// Window state (lives on the widget thread)
// ---------------------------------------------------------------------------

struct Ctx {
    gfx: Gfx,
    widget: HWND,
    flyout: HWND,
    shared: Widget,
    on_cmd: CmdHandler,
    tracking: bool,
    flyout_open: bool,
    drag_from: Option<POINT>,
    hidden_for_fullscreen: bool,
    light: bool,
    /// Last window size in pixels.
    size: (i32, i32),
    tick: u32,
}

thread_local! {
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
}

/// Runs `f` with the state unless it is already borrowed (re-entrant call).
fn with_ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> Option<R> {
    CTX.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn scale_of(hwnd: HWND) -> f32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        dpi as f32 / 96.0
    }
}

fn window_rect(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    r
}

fn work_area_for(r: &RECT) -> RECT {
    unsafe {
        let mon = MonitorFromRect(r, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        mi.rcWork
    }
}

fn is_fullscreen_app_running() -> bool {
    unsafe {
        matches!(
            SHQueryUserNotificationState(),
            Ok(s) if s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE
        )
    }
}

/// Default spot: on the taskbar, just left of the clock / notification area.
fn auto_position(w: i32, h: i32) -> (i32, i32) {
    unsafe {
        if let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
            let tb = window_rect(tray);
            let horizontal = (tb.right - tb.left) >= (tb.bottom - tb.top);
            let notify = FindWindowExW(Some(tray), None, w!("TrayNotifyWnd"), PCWSTR::null())
                .ok()
                .map(window_rect)
                .filter(|r| r.right > r.left);
            if horizontal {
                let right = notify.map(|n| n.left).unwrap_or(tb.right - 220);
                let x = (right - w - 6).max(tb.left);
                let y = tb.top + ((tb.bottom - tb.top) - h) / 2;
                return (x, y);
            } else {
                let bottom = notify.map(|n| n.top).unwrap_or(tb.bottom - 220);
                let x = tb.left + ((tb.right - tb.left) - w) / 2;
                return (x, (bottom - h - 6).max(tb.top));
            }
        }
        let wa = work_area_for(&RECT { left: 0, top: 0, right: 1, bottom: 1 });
        (wa.right - w - 12, wa.bottom - h - 12)
    }
}

impl Ctx {
    fn theme(&self, s: &UiSettings) -> Theme {
        let light = match s.theme.as_str() {
            "light" => true,
            "dark" => false,
            _ => self.light,
        };
        Theme { light }
    }

    /// Lays out and draws the widget; also moves it if needed.
    fn draw_widget(&mut self) {
        let (live, history, s) = {
            let m = self.shared.model.lock();
            (m.live.clone(), m.history.iter().copied().collect::<Vec<_>>(), m.settings.clone())
        };
        let visible = s.widget_enabled && !self.hidden_for_fullscreen;
        if !visible {
            unsafe {
                let _ = ShowWindow(self.widget, SW_HIDE);
            }
            self.hide_flyout();
            return;
        }
        let scale = scale_of(self.widget);
        let theme = self.theme(&s);
        let gfx = &self.gfx;
        let fs = s.font_size;
        let Ok(label) = gfx.format(fs, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING) else { return };
        let Ok(arrow) = gfx.format(fs, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING) else { return };

        let pad = 6.0_f32;
        let line_h = (fs * 1.38).round();
        let arrow_w = gfx.text_width("↓", &arrow) + 3.0;
        let value_w = gfx.text_width(&speed(999.9 * 1024.0 * 1024.0, s.bits), &label).ceil() + 2.0;
        let graph_w = if s.widget_graph == GraphStyle::Text { 0.0 } else { (fs * 4.2).round() };
        let gap = if graph_w > 0.0 { 6.0 } else { 0.0 };
        let w_dip = pad + graph_w + gap + arrow_w + value_w + pad;
        let h_dip = pad * 0.6 * 2.0 + line_h * 2.0;
        let w = (w_dip * scale).ceil() as i32;
        let h = (h_dip * scale).ceil() as i32;

        let down_c = color_hex(&s.down_color, 1.0);
        let up_c = color_hex(&s.up_color, 1.0);
        let opacity = (s.opacity as f32 / 100.0).max(0.012); // never 0: keep the mouse working

        let res = gfx.present(self.widget, w, h, scale, |g| {
            g.fill(rect(0.0, 0.0, w_dip, h_dip), 6.0, theme.background(opacity))?;
            // Graph
            if graph_w > 0.0 {
                let r = rect(pad, pad * 0.6 + 1.0, pad + graph_w, h_dip - pad * 0.6 - 1.0);
                g.fill(r, 2.0, theme.text(0.06))?;
                let n = if s.widget_graph == GraphStyle::Bars { 24 } else { HISTORY };
                let tail: Vec<Rate> = history.iter().rev().take(n).rev().copied().collect();
                let mut tail = tail;
                while tail.len() < n {
                    tail.insert(0, Rate::default());
                }
                let norm = |vals: Vec<f64>| -> Vec<f32> {
                    let max = vals.iter().cloned().fold(1024.0, f64::max);
                    vals.iter().map(|v| (v / max) as f32).collect()
                };
                let paint = |r: D2D_RECT_F, vals: Vec<f32>, c: D2D1_COLOR_F| -> Result<()> {
                    if s.widget_graph == GraphStyle::Bars {
                        g.bars(r, &vals, c)
                    } else {
                        g.area(r, &vals, c)
                    }
                };
                if s.widget_split {
                    let mid = (r.top + r.bottom) / 2.0;
                    paint(rect(r.left, r.top, r.right, mid - 1.0), norm(tail.iter().map(|x| x.down).collect()), D2D1_COLOR_F { a: 0.85, ..down_c })?;
                    paint(rect(r.left, mid + 1.0, r.right, r.bottom), norm(tail.iter().map(|x| x.up).collect()), D2D1_COLOR_F { a: 0.85, ..up_c })?;
                } else {
                    let max = tail.iter().map(|x| x.down.max(x.up)).fold(1024.0, f64::max);
                    let d: Vec<f32> = tail.iter().map(|x| (x.down / max) as f32).collect();
                    let u: Vec<f32> = tail.iter().map(|x| (x.up / max) as f32).collect();
                    paint(r, d, D2D1_COLOR_F { a: 0.7, ..down_c })?;
                    paint(r, u, D2D1_COLOR_F { a: 0.7, ..up_c })?;
                }
            }
            // Numbers
            let x0 = pad + graph_w + gap;
            let y0 = pad * 0.6;
            let lines = [("↓", live.internet.down, down_c), ("↑", live.internet.up, up_c)];
            for (i, (a, v, c)) in lines.iter().enumerate() {
                let top = y0 + i as f32 * line_h;
                g.text(a, &arrow, rect(x0, top, x0 + arrow_w, top + line_h), *c)?;
                g.text(&speed(*v, s.bits), &label, rect(x0 + arrow_w, top, w_dip - pad, top + line_h), theme.text(1.0))?;
            }
            Ok(())
        });
        if let Err(e) = res {
            eprintln!("widget draw failed: {e}");
        }

        // Position and visibility
        let (x, y) = match s.custom_position {
            Some((x, y)) if position_on_screen(x, y, w, h) => (x, y),
            _ => auto_position(w, h),
        };
        let cur = window_rect(self.widget);
        unsafe {
            if self.drag_from.is_none() && (cur.left != x || cur.top != y || self.size != (w, h)) {
                let _ = SetWindowPos(self.widget, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
            }
            if !IsWindowVisible(self.widget).as_bool() {
                let _ = ShowWindow(self.widget, SW_SHOWNOACTIVATE);
            }
        }
        self.size = (w, h);
        self.set_click_through(s.click_through);

        if self.flyout_open {
            self.draw_flyout();
        }
    }

    fn set_click_through(&self, on: bool) {
        unsafe {
            let ex = GetWindowLongPtrW(self.widget, GWL_EXSTYLE);
            let want = if on { ex | WS_EX_TRANSPARENT.0 as isize } else { ex & !(WS_EX_TRANSPARENT.0 as isize) };
            if want != ex {
                SetWindowLongPtrW(self.widget, GWL_EXSTYLE, want);
            }
        }
    }

    fn draw_flyout(&mut self) {
        let (live, s) = {
            let m = self.shared.model.lock();
            (m.live.clone(), m.settings.clone())
        };
        let scale = scale_of(self.widget);
        let theme = self.theme(&s);
        let gfx = &self.gfx;
        let (Ok(title), Ok(small), Ok(big), Ok(row), Ok(row_r)) = (
            gfx.format(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING),
            gfx.format(11.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING),
            gfx.format(17.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING),
            gfx.format(12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING),
            gfx.format(12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_TRAILING),
        ) else {
            return;
        };
        let down_c = color_hex(&s.down_color, 1.0);
        let up_c = color_hex(&s.up_color, 1.0);
        let plan = &live.plan;
        let apps: Vec<_> = live.apps.iter().filter(|a| a.internet.total() > 0.0).take(8).collect();
        let service = live.source == Source::Service;

        let w_dip = 310.0_f32;
        let pad = 14.0_f32;
        let mut h_dip = pad + 20.0 + 16.0 + 30.0 + 18.0;
        if plan.enabled {
            h_dip += 28.0;
        }
        h_dip += 14.0 + 22.0; // divider + "Online now"
        h_dip += if !service { 36.0 } else if apps.is_empty() { 22.0 } else { apps.len() as f32 * 22.0 };
        h_dip += pad;
        let w = (w_dip * scale).ceil() as i32;
        let h = (h_dip * scale).ceil() as i32;

        let res = gfx.present(self.flyout, w, h, scale, |g| {
            g.fill(rect(0.0, 0.0, w_dip, h_dip), 10.0, theme.background(0.97))?;
            let mut y = pad;
            let heading = if plan.enabled { "Data plan" } else { "This month" };
            g.text(heading, &title, rect(pad, y, w_dip - pad, y + 20.0), theme.text(1.0))?;
            y += 20.0;
            g.text(&plan.period_label, &small, rect(pad, y, w_dip - pad, y + 16.0), theme.text(0.6))?;
            y += 16.0;
            // Download / upload totals
            let col = (w_dip - 2.0 * pad) / 2.0;
            g.text(&format!("↓ {}", bytes(plan.down)), &big, rect(pad, y, pad + col, y + 30.0), down_c)?;
            g.text(&format!("↑ {}", bytes(plan.up)), &big, rect(pad + col, y, w_dip - pad, y + 30.0), up_c)?;
            y += 30.0;
            let total = if plan.enabled {
                format!("{} of {} used", bytes(plan.used), bytes(plan.limit))
            } else {
                format!("{} in total (internet only)", bytes(plan.down + plan.up))
            };
            g.text(&total, &small, rect(pad, y, w_dip - pad, y + 18.0), theme.text(0.75))?;
            y += 18.0;
            if plan.enabled {
                let frac = if plan.limit > 0 { (plan.used as f32 / plan.limit as f32).min(1.0) } else { 0.0 };
                let bar_c = match plan.state {
                    PlanState::Reached => rgba(0.9, 0.25, 0.25, 1.0),
                    PlanState::Warning | PlanState::OnTrack => rgba(0.96, 0.65, 0.15, 1.0),
                    PlanState::Ok => down_c,
                };
                g.fill(rect(pad, y + 8.0, w_dip - pad, y + 14.0), 3.0, theme.text(0.12))?;
                g.fill(rect(pad, y + 8.0, pad + (w_dip - 2.0 * pad) * frac, y + 14.0), 3.0, bar_c)?;
                let note = match plan.state {
                    PlanState::OnTrack => format!("On track to use {}", bytes(plan.projected)),
                    PlanState::Reached if plan.network_blocked => "Limit reached · internet blocked".into(),
                    PlanState::Reached => "Limit reached".into(),
                    _ => String::new(),
                };
                if !note.is_empty() {
                    g.text(&note, &small, rect(pad, y + 14.0, w_dip - pad, y + 28.0), bar_c)?;
                }
                y += 28.0;
            }
            g.fill(rect(pad, y + 7.0, w_dip - pad, y + 8.0), 0.0, theme.text(0.12))?;
            y += 14.0;
            g.text("Online now", &title, rect(pad, y, w_dip - pad, y + 22.0), theme.text(1.0))?;
            y += 22.0;
            if !service {
                g.text("Per-app data needs the background service.", &small, rect(pad, y, w_dip - pad, y + 18.0), theme.text(0.65))?;
                g.text("Open TheNetMonitor to install it.", &small, rect(pad, y + 18.0, w_dip - pad, y + 36.0), theme.text(0.65))?;
            } else if apps.is_empty() {
                g.text("No apps are using the internet.", &small, rect(pad, y, w_dip - pad, y + 22.0), theme.text(0.65))?;
            } else {
                for a in &apps {
                    let rates = format!("↓ {}  ↑ {}", speed(a.internet.down, s.bits), speed(a.internet.up, s.bits));
                    let rw = gfx.text_width(&rates, &row_r).min(170.0);
                    g.text(&a.name, &row, rect(pad, y, w_dip - pad - rw - 10.0, y + 22.0), theme.text(0.95))?;
                    g.text(&rates, &row_r, rect(w_dip - pad - rw - 4.0, y, w_dip - pad, y + 22.0), theme.text(0.7))?;
                    y += 22.0;
                }
            }
            Ok(())
        });
        if let Err(e) = res {
            eprintln!("flyout draw failed: {e}");
            return;
        }

        // Above the widget (or below if there is no room), inside the work area.
        let wr = window_rect(self.widget);
        let wa = work_area_for(&wr);
        let mut x = (wr.left + wr.right) / 2 - w / 2;
        x = x.clamp(wa.left + 8, (wa.right - w - 8).max(wa.left + 8));
        let gap = (8.0 * scale) as i32;
        let mut y = wr.top - h - gap;
        if y < wa.top {
            y = wr.bottom + gap;
        }
        unsafe {
            let _ = SetWindowPos(self.flyout, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    fn show_flyout(&mut self) {
        self.flyout_open = true;
        self.draw_flyout();
    }

    fn hide_flyout(&mut self) {
        if self.flyout_open {
            self.flyout_open = false;
            unsafe {
                let _ = ShowWindow(self.flyout, SW_HIDE);
            }
        }
    }

    fn keep_on_top(&self) {
        unsafe {
            if IsWindowVisible(self.widget).as_bool() && self.drag_from.is_none() {
                let _ = SetWindowPos(
                    self.widget,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
        }
    }

    fn housekeeping(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        let hide_fs = self.shared.model.lock().settings.hide_on_fullscreen;
        let fs = hide_fs && is_fullscreen_app_running();
        let mut redraw = fs != self.hidden_for_fullscreen;
        self.hidden_for_fullscreen = fs;
        if self.tick % 5 == 0 {
            let light = taskbar_is_light();
            if light != self.light {
                self.light = light;
                redraw = true;
            }
        }
        if self.tick % 2 == 0 {
            redraw = true; // follows taskbar moves and resolution changes
        }
        if redraw {
            self.draw_widget();
        }
        self.keep_on_top();
    }
}

fn position_on_screen(x: i32, y: i32, w: i32, h: i32) -> bool {
    let r = RECT { left: x, top: y, right: x + w, bottom: y + h };
    unsafe { !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid() }
}

fn send(cmd: WidgetCmd) {
    if let Some(cb) = with_ctx(|c| c.on_cmd.clone()) {
        cb(cmd);
    }
}

fn show_menu(hwnd: HWND) {
    let click_through = with_ctx(|c| c.shared.model.lock().settings.click_through).unwrap_or(false);
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open TheNetMonitor"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_APPS, w!("Apps using the internet"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let ct_flags = if click_through { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, ct_flags, MENU_CLICK_THROUGH, w!("Let clicks pass through"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_RESET_POS, w!("Move back next to the clock"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_HIDE, w!("Hide widget"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        match cmd.0 as usize {
            MENU_OPEN => send(WidgetCmd::OpenMain(None)),
            MENU_APPS => send(WidgetCmd::OpenMain(Some("apps"))),
            MENU_CLICK_THROUGH => send(WidgetCmd::ToggleClickThrough),
            MENU_RESET_POS => send(WidgetCmd::ResetPosition),
            MENU_HIDE => send(WidgetCmd::Hide),
            MENU_QUIT => send(WidgetCmd::Quit),
            _ => {}
        }
    }
}

fn lparam_point(lp: LPARAM) -> POINT {
    POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 }
}

unsafe extern "system" fn widget_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_APP_UPDATE | WM_APP_SETTINGS | WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_ctx(|c| c.draw_widget());
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            with_ctx(|c| {
                c.light = taskbar_is_light();
                c.draw_widget();
            });
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_HOUSEKEEPING => {
            with_ctx(|c| c.housekeeping());
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let start_drag = with_ctx(|c| {
                if !c.tracking {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_HOVER | TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 350,
                    };
                    let _ = TrackMouseEvent(&mut t);
                    c.tracking = true;
                }
                if let Some(from) = c.drag_from {
                    let p = lparam_point(lp);
                    if (p.x - from.x).abs() > 3 || (p.y - from.y).abs() > 3 {
                        c.drag_from = None;
                        c.hide_flyout();
                        return true;
                    }
                }
                false
            })
            .unwrap_or(false);
            if start_drag {
                // Hand the move over to Windows; ends with WM_EXITSIZEMOVE.
                let _ = ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            with_ctx(|c| c.drag_from = Some(lparam_point(lp)));
            SetCapture(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            with_ctx(|c| c.drag_from = None);
            let _ = ReleaseCapture();
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            send(WidgetCmd::OpenMain(None));
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            let r = window_rect(hwnd);
            send(WidgetCmd::Moved(r.left, r.top));
            LRESULT(0)
        }
        WM_MOUSEHOVER => {
            with_ctx(|c| c.show_flyout());
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            with_ctx(|c| {
                c.tracking = false;
                c.hide_flyout();
            });
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            with_ctx(|c| c.hide_flyout());
            show_menu(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn flyout_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Re-raises the widget right away when the taskbar comes to the front
/// (otherwise it would hide behind the taskbar until the next timer tick).
unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    with_ctx(|c| c.keep_on_top());
}

fn run(shared: Widget, on_cmd: CmdHandler) -> Result<()> {
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None)?.into();
        let widget_class = w!("TheNetMonitor.Widget");
        let flyout_class = w!("TheNetMonitor.Flyout");
        let cursor = LoadCursorW(None, IDC_ARROW).ok();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(widget_proc),
            hInstance: hinstance,
            hCursor: cursor.unwrap_or_default(),
            lpszClassName: widget_class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let fc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(flyout_proc),
            hInstance: hinstance,
            hCursor: cursor.unwrap_or_default(),
            lpszClassName: flyout_class,
            ..Default::default()
        };
        RegisterClassExW(&fc);

        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let widget = CreateWindowExW(ex, widget_class, w!("TheNetMonitor"), WS_POPUP, 0, 0, 10, 10, None, None, Some(hinstance), None)?;
        let flyout = CreateWindowExW(
            ex | WS_EX_TRANSPARENT,
            flyout_class,
            w!("TheNetMonitor usage"),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(hinstance),
            None,
        )?;

        let gfx = Gfx::new()?;
        shared.hwnd.store(widget.0 as isize, Ordering::Release);
        CTX.with(|c| {
            *c.borrow_mut() = Some(Ctx {
                gfx,
                widget,
                flyout,
                shared: shared.clone(),
                on_cmd,
                tracking: false,
                flyout_open: false,
                drag_from: None,
                hidden_for_fullscreen: false,
                light: taskbar_is_light(),
                size: (0, 0),
                tick: 0,
            })
        });
        with_ctx(|c| c.draw_widget());
        SetTimer(Some(widget), TIMER_HOUSEKEEPING, 1000, None);
        let _hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_foreground),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
