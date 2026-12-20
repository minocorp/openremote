use windows::Win32::{
    Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::{
        BeginPaint, CreateRoundRectRgn, DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
        DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect, GetStockObject, HDC,
        InvalidateRect, NULL_PEN, PAINTSTRUCT, RoundRect, SelectObject, SetBkMode, SetTextColor,
        SetWindowRgn, TRANSPARENT,
    },
    UI::WindowsAndMessaging::{
        HWND_TOPMOST, KillTimer, LWA_ALPHA, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetTimer, SetWindowPos, WINDOW_EX_STYLE,
        WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
        WM_PAINT, WM_SETTINGCHANGE, WM_TIMER, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    },
};

use crate::{
    error::{OsContext, WindowsError},
    host::system::{
        backend::SinkSlot,
        gdi::{Brush, Font, rgb},
        layout::{Bounds, IndicatorLayout, point_from_lparam},
        screen::primary_monitor,
    },
    win::window::{WindowHandler, WindowStyle, WindowThread},
};

const STYLE: WindowStyle = WindowStyle {
    ex_style: WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_LAYERED.0),
    style: WS_POPUP,
    on_input_desktop: true,
};
const TOPMOST_TIMER: usize = 1;
const TOPMOST_EVERY_MS: u32 = 1000;
const OPACITY: u8 = 235;
const BACKGROUND: COLORREF = rgb(0x20, 0x20, 0x20);
const BUTTON: COLORREF = rgb(0x45, 0x45, 0x45);
const LIVE_DOT: COLORREF = rgb(0xe5, 0x48, 0x4d);
const TEXT: COLORREF = rgb(0xff, 0xff, 0xff);

pub(super) fn show(label: &str, end: &str, sink: SinkSlot) -> Result<WindowThread, WindowsError> {
    let label: Vec<u16> = label.encode_utf16().collect();
    let end: Vec<u16> = end.encode_utf16().collect();
    WindowThread::spawn("openremote-indicator", STYLE, move || {
        Ok(Indicator {
            label,
            end,
            sink,
            drawing: None,
            pressed: false,
        })
    })
}

struct Drawing {
    layout: IndicatorLayout,
    font: Font,
}

struct Indicator {
    label: Vec<u16>,
    end: Vec<u16>,
    sink: SinkSlot,
    drawing: Option<Drawing>,
    pressed: bool,
}

impl Indicator {
    fn place(&mut self, hwnd: HWND) -> Result<(), WindowsError> {
        let monitor = primary_monitor()?;
        let font = Font::new(monitor.dpi)?;
        let layout = IndicatorLayout::new(
            monitor.work,
            monitor.dpi,
            font.extent(&self.label),
            font.extent(&self.end),
        );
        let window = layout.window;
        unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                window.x,
                window.y,
                window.w,
                window.h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
        .os("SetWindowPos")?;
        clip_to_pill(hwnd, window);
        self.drawing = Some(Drawing { layout, font });
        Ok(())
    }

    fn replace(&mut self, hwnd: HWND) {
        if let Err(error) = self.place(hwnd) {
            tracing::warn!(%error, "the connection indicator could not be placed");
        }
        unsafe { InvalidateRect(Some(hwnd), None, false) }.ok().ok();
    }

    fn on_button(&self, lparam: LPARAM) -> bool {
        let (x, y) = point_from_lparam(lparam.0);
        self.drawing
            .as_ref()
            .is_some_and(|drawing| drawing.layout.button.contains(x, y))
    }

    fn released(&mut self, lparam: LPARAM) {
        let clicked = self.pressed && self.on_button(lparam);
        self.pressed = false;
        if clicked && let Some(sink) = self.sink.current() {
            sink.end_requested();
        }
    }

    fn paint(&self, hwnd: HWND) {
        let mut paint = PAINTSTRUCT::default();
        let dc = unsafe { BeginPaint(hwnd, &raw mut paint) };
        if let Some(drawing) = &self.drawing {
            draw(dc, drawing, &self.label, &self.end);
        }
        unsafe { EndPaint(hwnd, &raw const paint) }.ok().ok();
    }
}

impl WindowHandler for Indicator {
    fn created(&mut self, hwnd: HWND) -> Result<(), WindowsError> {
        self.place(hwnd)?;
        unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), OPACITY, LWA_ALPHA) }
            .os("SetLayeredWindowAttributes")?;
        unsafe { SetTimer(Some(hwnd), TOPMOST_TIMER, TOPMOST_EVERY_MS, None) };
        Ok(())
    }

    fn message(&mut self, hwnd: HWND, message: u32, _wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match message {
            WM_PAINT => self.paint(hwnd),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_MOUSEACTIVATE => return Some(LRESULT(isize::try_from(MA_NOACTIVATE).unwrap_or_default())),
            WM_LBUTTONDOWN => self.pressed = self.on_button(lparam),
            WM_LBUTTONUP => self.released(lparam),
            WM_TIMER => stay_on_top(hwnd),
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => self.replace(hwnd),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn destroying(&mut self, hwnd: HWND) {
        unsafe { KillTimer(Some(hwnd), TOPMOST_TIMER) }.ok();
    }
}

fn stay_on_top(hwnd: HWND) {
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
    .ok();
}

fn clip_to_pill(hwnd: HWND, window: Bounds) {
    let region = unsafe { CreateRoundRectRgn(0, 0, window.w + 1, window.h + 1, window.h, window.h) };
    if region.is_invalid() {
        return;
    }
    if unsafe { SetWindowRgn(hwnd, Some(region), true) } == 0 {
        unsafe { DeleteObject(region.into()) }.ok().ok();
    }
}

fn draw(dc: HDC, drawing: &Drawing, label: &[u16], end: &[u16]) {
    let layout = drawing.layout;
    let background = Brush::solid(BACKGROUND);
    let dot = Brush::solid(LIVE_DOT);
    let button = Brush::solid(BUTTON);
    let whole = rect(Bounds {
        w: layout.window.w,
        h: layout.window.h,
        ..Bounds::default()
    });
    unsafe { FillRect(dc, &raw const whole, background.handle()) };
    let previous_pen = unsafe { SelectObject(dc, GetStockObject(NULL_PEN)) };
    let previous_brush = unsafe { SelectObject(dc, dot.object()) };
    let circle = layout.dot;
    unsafe { Ellipse(dc, circle.x, circle.y, circle.right() + 1, circle.bottom() + 1) }
        .ok()
        .ok();
    unsafe { SelectObject(dc, button.object()) };
    let pill = layout.button;
    unsafe {
        RoundRect(
            dc,
            pill.x,
            pill.y,
            pill.right() + 1,
            pill.bottom() + 1,
            pill.h,
            pill.h,
        )
    }
    .ok()
    .ok();
    unsafe {
        SelectObject(dc, previous_brush);
        SelectObject(dc, previous_pen);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, TEXT);
    }
    let previous_font = unsafe { SelectObject(dc, drawing.font.object()) };
    draw_text(dc, label, layout.label, DT_LEFT | DT_END_ELLIPSIS);
    draw_text(dc, end, layout.button, DT_CENTER);
    unsafe { SelectObject(dc, previous_font) };
}

fn draw_text(dc: HDC, text: &[u16], bounds: Bounds, alignment: DRAW_TEXT_FORMAT) {
    let mut text = text.to_vec();
    let mut area = rect(bounds);
    unsafe {
        DrawTextW(
            dc,
            &mut text,
            &raw mut area,
            alignment | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        )
    };
}

const fn rect(bounds: Bounds) -> RECT {
    RECT {
        left: bounds.x,
        top: bounds.y,
        right: bounds.right(),
        bottom: bounds.bottom(),
    }
}
