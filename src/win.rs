//! Shows the program in a layered window on Windows.
//!
//! A layered window gets its pixels, alpha included, from an image in memory
//! that the program hands over with `UpdateLayeredWindow`, and Windows
//! composites it itself. A window drawn through the GPU instead depends on the
//! graphics driver passing its alpha on, which some don't
//! (https://github.com/emilk/egui/issues/4451).
//!
//! Windows draws no title bar or borders for such a window, so the program
//! draws the title bar, and this file makes it and the window's edges act like
//! them.

use std::error::Error;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ADD, VK_ESCAPE,
    VK_NUMPAD0, VK_OEM_MINUS, VK_OEM_PLUS, VK_SUBTRACT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetMessageW, GetWindowLongPtrW, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
    HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IDC_ARROW, LoadCursorW,
    MINMAXINFO, MSG, PostQuitMessage, RegisterClassW, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow,
    WM_CAPTURECHANGED, WM_DESTROY, WM_DPICHANGED, WM_GETMINMAXINFO, WM_KEYDOWN, WM_KILLFOCUS,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_NCHITTEST, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SIZE, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_TOPMOST,
    WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
};

use crate::{
    App, BORDER, Button, Command, INITIAL_SIZE, Input, Key, Layout, MIN_SIZE, Point, TITLE,
    TITLE_HEIGHT, point, status,
};

/// windows-sys has this only with the `Win32_UI_Controls` feature.
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Width of the window's edges that resize it, in points.
const EDGE: f32 = 6.0;

/// Converts a string to the NUL-terminated UTF-16 that Windows takes.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn last_error() -> Box<dyn Error> {
    std::io::Error::last_os_error().into()
}

/// The signed x and y packed into a message's `LPARAM`.
fn lparam_point(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam & 0xFFFF) as u16 as i16;
    let y = ((lparam >> 16) & 0xFFFF) as u16 as i16;
    (i32::from(x), i32::from(y))
}

fn key(vk: u16) -> Option<Key> {
    Some(match vk {
        VK_OEM_MINUS | VK_SUBTRACT => Key::Minus,
        VK_OEM_PLUS | VK_ADD => Key::Plus,
        0x30 | VK_NUMPAD0 => Key::Zero, // 0
        0x4E => Key::N,
        0x53 => Key::S,
        0x44 => Key::D,
        0x51 => Key::Q,
        VK_ESCAPE => Key::Escape,
        _ => return None,
    })
}

/// The image the window shows, in memory that `UpdateLayeredWindow` can read.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: u32,
    height: u32,
}

impl Surface {
    fn new(width: u32, height: u32) -> Result<Self, Box<dyn Error>> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: plain GDI calls; every handle made is freed in `drop`, or here
        // if a later call fails.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(last_error());
            }
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                let error = last_error();
                DeleteDC(dc);
                return Err(error);
            }
            let previous = SelectObject(dc, bitmap);
            Ok(Self {
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
                width,
                height,
            })
        }
    }

    /// Copies a frame in, converting premultiplied RGBA to the premultiplied
    /// BGRA that Windows takes.
    ///
    /// Clicks go through a layered window where it is fully clear, to whatever
    /// is behind it. The heading line has to follow the pointer over the map
    /// inside the dial, so nothing is fully clear: an alpha of 1 in 255 can't be
    /// seen, but keeps the clicks.
    fn copy(&mut self, rgba: &[u8]) {
        let len = self.width as usize * self.height as usize * 4;
        assert_eq!(rgba.len(), len, "frame is the surface's size");
        // SAFETY: the DIB section holds `width` x `height` 32-bit pixels.
        let bgra = unsafe { std::slice::from_raw_parts_mut(self.bits, len) };
        for (dst, src) in bgra.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
            dst.copy_from_slice(&[src[2], src[1], src[0], src[3].max(1)]);
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the handles were made in `new` and are used nowhere else.
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// Something to do to the window that makes Windows call the window procedure
/// again before it returns, so it is done once the `Window` is no longer
/// borrowed.
enum Action {
    /// Move and resize the window to this rectangle, in screen pixels.
    Place(RECT),
    Capture,
    Release,
    Close,
}

struct Window {
    app: App,
    hwnd: HWND,
    /// The window's size in pixels, and pixels per point.
    width: u32,
    height: u32,
    scale: f32,
    surface: Option<Surface>,
    /// Where the pointer is, while it is over the window.
    pointer: Option<Point>,
    /// Whether the close button was pressed and not let go yet.
    closing: bool,
}

impl Window {
    fn layout(&self) -> Layout {
        self.app.layout(self.width, self.height, self.scale)
    }

    /// Returns the window's size in pixels for a dial of `size` points.
    fn size_for(&self, size: f32) -> (i32, i32) {
        let layout = self.layout();
        let border = layout.border();
        let width = layout.pixels(size) + 2.0 * border;
        let height = layout.pixels(size + status::HEIGHT) + layout.title_bar_height() + border;
        (width as i32, height as i32)
    }

    /// Draws the window anew, if anything changed.
    fn redraw(&mut self) {
        let layout = self.layout();
        if let Some(pointer) = self.pointer {
            self.app.point_at(pointer, layout);
        }
        let Some(frame) = self.app.render(layout) else {
            return;
        };
        let (width, height) = (frame.width(), frame.height());
        let fits = matches!(&self.surface, Some(s) if (s.width, s.height) == (width, height));
        if !fits {
            self.surface = None; // free the old one first
            match Surface::new(width, height) {
                Ok(surface) => self.surface = Some(surface),
                Err(_) => {
                    self.app.forget_frame(); // try again next time
                    return;
                }
            }
        }
        let surface = self.surface.as_mut().expect("just made");
        surface.copy(frame.data());

        let size = SIZE {
            cx: width as i32,
            cy: height as i32,
        };
        let origin = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: the window and surface are alive. The size is the window's, so
        // the window doesn't change size and this doesn't call back into the
        // window procedure.
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                null_mut(),
                null(),
                &size,
                surface.dc,
                &origin,
                0,
                &blend,
                ULW_ALPHA,
            );
        }
    }

    /// Passes input to the program. Returns what to do to the window.
    fn input(&mut self, input: Input) -> Option<Action> {
        let layout = self.layout();
        let action = match self.app.handle(input, layout)? {
            Command::Close => Action::Close,
            Command::Decorations(on) => {
                // Grow or shrink the window by the title bar at the top and the
                // border on the other sides, so the dial stays where it is on the
                // screen.
                let sign = if on { 1 } else { -1 };
                let bar = sign * layout.pixels(TITLE_HEIGHT) as i32;
                let border = sign * layout.pixels(BORDER) as i32;
                let mut rect = window_rect(self.hwnd);
                rect.top -= bar;
                rect.left -= border;
                rect.right += border;
                rect.bottom += border;
                Action::Place(rect)
            }
        };
        Some(action)
    }

    /// Returns what part of the window `pos`, in pixels from the window's top
    /// left corner, is on, as `WM_NCHITTEST` answers it.
    fn hit_test(&self, pos: Point) -> u32 {
        let layout = self.layout();
        if !layout.title_bar {
            return HTCLIENT;
        }
        let edge = layout.pixels(EDGE);
        let (width, height) = (self.width as f32, self.height as f32);
        let left = pos.x < edge;
        let right = pos.x >= width - edge;
        let top = pos.y < edge;
        let bottom = pos.y >= height - edge;
        match (left, right, top, bottom) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, ..) => HTLEFT,
            (_, true, ..) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (.., true) => HTBOTTOM,
            _ if layout.close_button().is_some_and(|c| c.contains(pos)) => HTCLIENT,
            _ if layout.title_area().is_some_and(|t| t.contains(pos)) => HTCAPTION,
            _ => HTCLIENT,
        }
    }

    fn on_close_button(&self, pos: Point) -> bool {
        self.layout()
            .close_button()
            .is_some_and(|c| c.contains(pos))
    }

    /// Handles a message. Returns its result if it was handled, and what to do
    /// to the window after.
    fn message(
        &mut self,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> (Option<LRESULT>, Option<Action>) {
        let mut action = None;
        match msg {
            WM_SIZE => {
                let (width, height) = lparam_point(lparam);
                self.width = width.max(0) as u32;
                self.height = height.max(0) as u32;
            }
            WM_DPICHANGED => {
                self.scale = f32::from(wparam as u16) / 96.0;
                // SAFETY: the message carries the rectangle Windows suggests.
                action = Some(Action::Place(unsafe { *(lparam as *const RECT) }));
            }
            WM_GETMINMAXINFO => {
                let (width, height) = self.size_for(MIN_SIZE);
                // SAFETY: the message carries a structure to fill in.
                let info = unsafe { &mut *(lparam as *mut MINMAXINFO) };
                info.ptMinTrackSize = POINT {
                    x: width,
                    y: height,
                };
                return (Some(0), None);
            }
            WM_NCHITTEST => {
                let (x, y) = lparam_point(lparam);
                let rect = window_rect(self.hwnd);
                let pos = point((x - rect.left) as f32, (y - rect.top) as f32);
                return (Some(self.hit_test(pos) as LRESULT), None);
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_point(lparam);
                let pos = point(x as f32, y as f32);
                if self.pointer.is_none() {
                    // Ask for WM_MOUSELEAVE.
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    // SAFETY: the structure is filled in for this window.
                    unsafe { TrackMouseEvent(&mut track) };
                }
                self.pointer = Some(pos);
                self.app.close_hot = self.on_close_button(pos);
                action = self.input(Input::PointerMoved(pos));
            }
            WM_MOUSELEAVE => {
                self.pointer = None;
                self.app.close_hot = false;
                self.closing = false;
            }
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_point(lparam);
                let pos = point(x as f32, y as f32);
                if self.on_close_button(pos) {
                    self.closing = true;
                } else {
                    action = self.input(Input::Button {
                        button: Button::Primary,
                        pressed: true,
                        pos,
                    });
                }
            }
            WM_LBUTTONUP => {
                let (x, y) = lparam_point(lparam);
                if std::mem::take(&mut self.closing)
                    && self.on_close_button(point(x as f32, y as f32))
                {
                    action = Some(Action::Close);
                }
            }
            WM_RBUTTONDOWN | WM_RBUTTONUP => {
                let (x, y) = lparam_point(lparam);
                let pressed = msg == WM_RBUTTONDOWN;
                action = self.input(Input::Button {
                    button: Button::Secondary,
                    pressed,
                    pos: point(x as f32, y as f32),
                });
                // Keep getting the pointer while the dial turns, even outside the
                // window.
                if action.is_none() {
                    action = Some(if pressed {
                        Action::Capture
                    } else {
                        Action::Release
                    });
                }
            }
            WM_CAPTURECHANGED | WM_KILLFOCUS => action = self.input(Input::FocusLost),
            WM_KEYDOWN => {
                let repeat = lparam & (1 << 30) != 0;
                if let Some(key) = key(wparam as u16) {
                    action = self.input(Input::Key { key, repeat });
                }
            }
            _ => return (None, None),
        }
        // A window placed anew is drawn on WM_SIZE, at its new size and scale.
        if !matches!(action, Some(Action::Place(_))) {
            self.redraw();
        }
        (None, action)
    }
}

fn window_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: the window is alive.
    unsafe { GetWindowRect(hwnd, &mut rect) };
    rect
}

/// Does something to the window that calls the window procedure again.
fn act(hwnd: HWND, action: Action) {
    // SAFETY: the window is alive, and no `Window` is borrowed.
    unsafe {
        match action {
            Action::Place(r) => {
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    flags,
                );
            }
            Action::Capture => {
                SetCapture(hwnd);
            }
            Action::Release => {
                ReleaseCapture();
            }
            Action::Close => {
                DestroyWindow(hwnd);
            }
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the pointer is the `Window` that `run` leaked for this window, or
    // null before it is set and after it is freed.
    let window = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Window;
    if window.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_NCDESTROY {
        // SAFETY: as above; nothing else uses the window from here on.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(window));
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
    }
    if msg == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    // SAFETY: the borrow ends before anything below calls back in here.
    let (result, action) = unsafe { (*window).message(msg, wparam, lparam) };
    if let Some(action) = action {
        act(hwnd, action);
        // Toggling the title bar changes the frame even if the window's size
        // doesn't change.
        // SAFETY: as above, if the window is still alive.
        let window = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Window;
        if !window.is_null() {
            unsafe { (*window).redraw() };
        }
    }
    match result {
        Some(result) => result,
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn run(app: App) -> Result<(), Box<dyn Error>> {
    let class = wide("protractor");
    let title = wide(TITLE);
    // SAFETY: plain Win32 calls, with pointers to strings that outlive them.
    unsafe {
        // Draw sharp at any display scale.
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(last_error());
        }
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_APPWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1,
            1,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return Err(last_error());
        }

        let window = Box::new(Window {
            app,
            hwnd,
            width: 1,
            height: 1,
            scale: GetDpiForWindow(hwnd).max(96) as f32 / 96.0,
            surface: None,
            pointer: None,
            closing: false,
        });
        let (width, height) = window.size_for(INITIAL_SIZE);
        let mut rect = window_rect(hwnd);
        rect.right = rect.left + width;
        rect.bottom = rect.top + height;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(window) as isize);
        act(hwnd, Action::Place(rect));
        ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, null_mut(), 0, 0) {
                0 => return Ok(()),
                -1 => return Err(format!("GetMessageW failed: {}", GetLastError()).into()),
                _ => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}
