//! The options window. It runs on its own thread, so dragging it never stalls the bar.
use crate::audio::{BANDS, FIRST_HZ, LAST_HZ};
use crate::options::{self, *};
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};
use windows_numerics::Vector2;

/// What the bar shows right now, so the window can show it next to the sliders.
#[derive(Clone, Copy)]
pub struct Live {
    pub bands: [f32; BANDS],
    pub kick: f32,
    pub snare: f32,
    pub color: [f32; 3],
}

impl Live {
    pub const QUIET: Self = Self { bands: [0.0; BANDS], kick: 0.0, snare: 0.0, color: [0.75, 0.8, 1.0] };
}

pub static LIVE: Mutex<Live> = Mutex::new(Live::QUIET);

const CLASS: PCWSTR = w!("OvertoneOptions");
/// All sizes are in units of 1/96 inch and scale with the display.
const SIZE: (f32, f32) = (760.0, 542.0);
const COLUMN: f32 = 332.0;
const GREY: [f32; 3] = [0.62, 0.62, 0.65];
const WHITE: [f32; 3] = [0.95, 0.95, 0.96];

/// Things that take the focus, in Tab order: every option, then these two.
const AUTOSTART: usize = COUNT;
const RESET: usize = COUNT + 1;
const STOPS: usize = COUNT + 2;

struct Row {
    /// The option, or the low end of a range.
    option: usize,
    x: f32,
    y: f32,
}

const HEADERS: [(&str, f32, f32); 4] =
    [("KICK", 32.0, 24.0), ("SNARE AND CLAP", 32.0, 254.0), ("WAVE", 396.0, 24.0), ("BAR", 396.0, 274.0)];

const fn row(option: usize, x: f32, y: f32) -> Row {
    Row { option, x, y }
}

const ROWS: [Row; 12] = [
    row(KICK_LOW, 32.0, 50.0),
    row(KICK_SENSITIVITY, 32.0, 130.0),
    row(KICK_PULSE, 32.0, 186.0),
    row(SNARE_LOW, 32.0, 280.0),
    row(SNARE_SENSITIVITY, 32.0, 360.0),
    row(SNARE_GLOW, 32.0, 416.0),
    row(REACTIVITY, 396.0, 50.0),
    row(SMOOTHING, 396.0, 106.0),
    row(DETAIL, 396.0, 162.0),
    row(BEHIND_LYRICS, 396.0, 218.0),
    row(BACKGROUND, 396.0, 300.0),
    row(LYRICS_SHIFT, 396.0, 356.0),
];
/// What each switch toggles, its label and its height. All are in the right column.
const SWITCHES: [(usize, &str, f32); 2] =
    [(HIDE_ON_FULLSCREEN, TABLE[HIDE_ON_FULLSCREEN].label, 414.0), (AUTOSTART, "Start with Windows", 448.0)];
const SWITCH_X: f32 = 396.0;
const RESET_BOX: D2D_RECT_F = D2D_RECT_F { left: 568.0, top: 488.0, right: 728.0, bottom: 520.0 };

impl Row {
    fn is_range(&self) -> bool {
        matches!(self.option, KICK_LOW | SNARE_LOW)
    }

    fn track(&self) -> f32 {
        self.y + if self.is_range() { 62.0 } else { 34.0 }
    }

    /// Horizontal position of an option's handle.
    fn handle(&self, option: usize) -> f32 {
        self.x + TABLE[option].place(options::get(option)) * COLUMN
    }
}

/// Opens the window, or brings it to the front.
pub fn open() {
    std::thread::spawn(|| {
        if let Err(e) = run() {
            eprintln!("options window: {e}");
        }
    });
}

struct Panel {
    d2d: ID2D1Factory,
    target: Option<(ID2D1HwndRenderTarget, ID2D1SolidColorBrush)>,
    /// Labels, headers, values.
    fonts: [IDWriteTextFormat; 3],
    focus: usize,
    /// Show the focus only once the keyboard is used.
    keyboard: bool,
    dragging: Option<usize>,
    autostart: bool,
}

fn run() -> Result<()> {
    unsafe {
        if let Ok(open) = FindWindowW(CLASS, None) {
            _ = SetForegroundWindow(open);
            return Ok(());
        }
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let font = |weight, size| {
            dwrite.CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )
        };
        let fonts = [
            font(DWRITE_FONT_WEIGHT_NORMAL, 14.0)?,
            font(DWRITE_FONT_WEIGHT_BOLD, 11.5)?,
            font(DWRITE_FONT_WEIGHT_NORMAL, 13.0)?,
        ];
        fonts[2].SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
        let mut panel = Panel {
            d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
            target: None,
            fonts,
            focus: 0,
            keyboard: false,
            dragging: None,
            autostart: options::starts_with_windows(),
        };

        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class); // Fails harmlessly the second time.
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let dpi = GetDpiForSystem();
        let scale = dpi as f32 / 96.0;
        let mut r = RECT { right: (SIZE.0 * scale) as i32, bottom: (SIZE.1 * scale) as i32, ..Default::default() };
        AdjustWindowRectExForDpi(&mut r, style, false, WINDOW_EX_STYLE(0), dpi)?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("Overtone options"),
            style,
            (GetSystemMetrics(SM_CXSCREEN) - w) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - h) / 2,
            w,
            h,
            None,
            None,
            Some(instance),
            None,
        )?;
        let dark = 1i32;
        _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&raw mut panel) as isize);
        SetTimer(Some(hwnd), 1, 33, None);
        _ = ShowWindow(hwnd, SW_SHOW);
        _ = SetForegroundWindow(hwnd);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            DispatchMessageW(&msg);
        }
        options::save();
        Ok(())
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let panel = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Panel;
        if panel.is_null() {
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        let mouse = || {
            let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
            ((lp.0 as i16) as f32 / scale, ((lp.0 >> 16) as i16) as f32 / scale)
        };
        match msg {
            WM_PAINT => {
                if let Err(e) = (*panel).draw(hwnd) {
                    eprintln!("options window: {e}");
                    (*panel).target = None; // Rebuilt on the next tick.
                }
                _ = ValidateRect(Some(hwnd), None);
            }
            WM_TIMER => _ = InvalidateRect(Some(hwnd), None, false),
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                (*panel).press(mouse());
            }
            WM_MOUSEMOVE => (*panel).drag(mouse().0),
            WM_LBUTTONUP => {
                _ = ReleaseCapture();
                if (*panel).dragging.take().is_some() {
                    options::save();
                }
            }
            WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => _ = DestroyWindow(hwnd),
            WM_KEYDOWN => (*panel).key(VIRTUAL_KEY(wp.0 as u16)),
            WM_KEYUP => options::save(),
            WM_DPICHANGED => {
                let r = &*(lp.0 as *const RECT);
                (*panel).target = None;
                _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER);
            }
            WM_DESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}

impl Panel {
    fn press(&mut self, (x, y): (f32, f32)) {
        self.keyboard = false;
        for row in &ROWS {
            if (row.x - 12.0..row.x + COLUMN + 12.0).contains(&x) && (y - row.track()).abs() < 17.0 {
                let mut option = row.option;
                // Take the nearer end of a range. The middle between the ends decides.
                if row.is_range() && x > (row.handle(option) + row.handle(option + 1)) / 2.0 {
                    option += 1;
                }
                (self.focus, self.dragging) = (option, Some(option));
                self.drag(x);
            }
        }
        for (stop, _, top) in SWITCHES {
            if x > SWITCH_X - 8.0 && (y - top - 11.0).abs() < 16.0 {
                self.activate(stop);
            }
        }
        let r = RESET_BOX;
        if (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y) {
            self.activate(RESET);
        }
    }

    fn drag(&mut self, x: f32) {
        if let Some(option) = self.dragging
            && let Some(row) = ROWS.iter().find(|r| r.option == option || (r.is_range() && r.option + 1 == option))
        {
            options::set(option, TABLE[option].value((x - row.x) / COLUMN));
        }
    }

    fn activate(&mut self, stop: usize) {
        self.focus = stop;
        if stop == AUTOSTART {
            options::start_with_windows(!self.autostart);
            self.autostart = options::starts_with_windows();
        } else if stop == HIDE_ON_FULLSCREEN {
            options::set(stop, if options::is_on(stop) { 0.0 } else { 1.0 });
            options::save();
        } else if stop == RESET {
            options::reset();
            options::save();
        }
    }

    fn key(&mut self, key: VIRTUAL_KEY) {
        self.keyboard = true;
        let nudge = |by: f32| {
            if self.focus != HIDE_ON_FULLSCREEN
                && let Some(o) = TABLE.get(self.focus)
            {
                options::set(self.focus, o.value(o.place(options::get(self.focus)) + by));
            }
        };
        match key {
            VK_TAB if unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 => self.focus = (self.focus + STOPS - 1) % STOPS,
            VK_TAB => self.focus = (self.focus + 1) % STOPS,
            VK_LEFT | VK_DOWN => nudge(-0.01),
            VK_RIGHT | VK_UP => nudge(0.01),
            VK_SPACE | VK_RETURN => self.activate(self.focus),
            _ => {}
        }
    }

    fn draw(&mut self, hwnd: HWND) -> Result<()> {
        if self.target.is_none() {
            let mut r = RECT::default();
            unsafe {
                GetClientRect(hwnd, &mut r)?;
                let dpi = GetDpiForWindow(hwnd) as f32;
                let target = self.d2d.CreateHwndRenderTarget(
                    &D2D1_RENDER_TARGET_PROPERTIES { dpiX: dpi, dpiY: dpi, ..Default::default() },
                    &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                        hwnd,
                        pixelSize: D2D_SIZE_U { width: r.right as u32, height: r.bottom as u32 },
                        ..Default::default()
                    },
                )?;
                let brush = target.CreateSolidColorBrush(&color(WHITE, 1.0), None)?;
                self.target = Some((target, brush));
            }
        }
        let (t, brush) = self.target.as_ref().unwrap();
        let live = *LIVE.lock().unwrap();
        let accent = live.color;
        unsafe {
            let ink = |c: [f32; 3], a: f32| {
                brush.SetColor(&color(c, a));
                brush
            };
            let text = |s: &str, font: usize, x: f32, y: f32, w: f32| {
                let s: Vec<u16> = s.encode_utf16().collect();
                let area = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + 24.0 };
                t.DrawText(&s, &self.fonts[font], &area, brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
            };
            let bar = |x0: f32, x1: f32, y: f32, half: f32| {
                let rect = D2D_RECT_F { left: x0, top: y - half, right: x1.max(x0), bottom: y + half };
                t.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: half, radiusY: half }, brush);
            };
            let dot = |x: f32, y: f32, r: f32| {
                t.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { x, y }, radiusX: r, radiusY: r }, brush);
            };
            let focused = |stop: usize| self.keyboard && self.focus == stop;

            t.BeginDraw();
            t.Clear(Some(&color([0.085, 0.085, 0.095], 1.0)));
            for (header, x, y) in HEADERS {
                ink(accent, 1.0);
                text(header, 1, x, y, COLUMN);
            }

            for row in &ROWS {
                let o = &TABLE[row.option];
                let y = row.track();
                ink(WHITE, 1.0);
                text(o.label, 0, row.x, row.y, COLUMN);
                ink(GREY, 1.0);
                text(&value_text(row), 2, row.x, row.y, COLUMN);

                let end = row.handle(row.option + usize::from(row.is_range()));
                let start = match o.unit {
                    _ if row.is_range() => row.handle(row.option),
                    Unit::Seconds => row.x + COLUMN / 2.0,
                    _ => row.x,
                };
                if row.is_range() {
                    // The live spectrum of this slider's span. Bright bars are inside the chosen range.
                    const BARS: usize = 66;
                    let step = COLUMN / BARS as f32;
                    for i in 0..BARS {
                        let x = row.x + (i as f32 + 0.5) * step;
                        let level = level_at(&live.bands, o.value((i as f32 + 0.5) / BARS as f32));
                        let inside = (start..=end).contains(&x);
                        ink(if inside { accent } else { GREY }, if inside { 0.85 } else { 0.25 });
                        let rect = D2D_RECT_F { left: x - 1.5, right: x + 1.5, top: y - 9.0 - 26.0 * level, bottom: y - 8.0 };
                        t.FillRectangle(&rect, brush);
                    }
                    // A lamp right after the label flashes on every detected hit.
                    let hit = if row.option == KICK_LOW { live.kick } else { live.snare };
                    let x = row.x + if row.option == KICK_LOW { 84.0 } else { 154.0 };
                    ink(accent, 0.12 + 0.88 * hit.min(1.0));
                    dot(x, row.y + 10.0, 4.0 + 1.5 * hit.min(1.0));
                }
                ink(WHITE, 0.14);
                bar(row.x, row.x + COLUMN, y, 2.0);
                ink(accent, 0.95);
                bar(start.min(end), start.max(end), y, 2.0);
                for option in row.option..=row.option + usize::from(row.is_range()) {
                    let x = row.handle(option);
                    if focused(option) || self.dragging == Some(option) {
                        ink(accent, 0.35);
                        dot(x, y, 13.0);
                    }
                    ink(WHITE, 1.0);
                    dot(x, y, 7.0);
                }
            }

            for (stop, label, top) in SWITCHES {
                let on = if stop == AUTOSTART { self.autostart } else { options::is_on(stop) };
                let (right, y) = (SWITCH_X + COLUMN, top + 11.0);
                ink(WHITE, 1.0);
                text(label, 0, SWITCH_X, top + 1.0, COLUMN);
                if focused(stop) {
                    ink(accent, 0.35);
                    bar(right - 44.0, right + 4.0, y, 14.0);
                }
                ink(if on { accent } else { WHITE }, if on { 0.95 } else { 0.18 });
                bar(right - 40.0, right, y, 10.0);
                ink(if on { [0.08; 3] } else { WHITE }, 1.0);
                dot(if on { right - 10.0 } else { right - 30.0 }, y, 6.5);
            }

            let button = D2D1_ROUNDED_RECT { rect: RESET_BOX, radiusX: 7.0, radiusY: 7.0 };
            ink(WHITE, 0.10);
            t.FillRoundedRectangle(&button, brush);
            if focused(RESET) {
                ink(accent, 1.0);
                t.DrawRoundedRectangle(&button, brush, 2.0, None);
            }
            ink(WHITE, 1.0);
            text("Reset to defaults", 0, RESET_BOX.left + 24.0, RESET_BOX.top + 6.0, 140.0);
            t.EndDraw(None, None)
        }
    }
}

fn color([r, g, b]: [f32; 3], a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn value_text(row: &Row) -> String {
    let hz = |v: f32| if v < 1_000.0 { format!("{v:.0} Hz") } else { format!("{:.1} kHz", v / 1_000.0) };
    let v = options::get(row.option);
    match TABLE[row.option].unit {
        Unit::Hz => format!("{} to {}", hz(v), hz(options::get(row.option + 1))),
        Unit::Percent => format!("{:.0}%", v * 100.0),
        Unit::Decibels => format!("{v:.0} dB"),
        Unit::Seconds if v.abs() < 0.03 => "as published".into(),
        Unit::Seconds => format!("{:.2} s {}", v.abs(), if v > 0.0 { "earlier" } else { "later" }),
    }
}

/// Spectrum level at a frequency, 0 to 1.
fn level_at(bands: &[f32; BANDS], hz: f32) -> f32 {
    let at = (hz / FIRST_HZ).ln() / (LAST_HZ / FIRST_HZ).ln() * BANDS as f32 - 0.5;
    let at = at.clamp(0.0, BANDS as f32 - 1.001);
    let (i, t) = (at as usize, at.fract());
    bands[i] * (1.0 - t) + bands[i + 1] * t
}
