use std::{
    cell::RefCell,
    sync::mpsc,
    thread::{self, JoinHandle},
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetMessageW,
            GetWindowLongPtrW, IDC_ARROW, LoadCursorW, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
            SetWindowLongPtrW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_DESTROY,
            WNDCLASSW, WS_POPUP,
        },
    },
    core::w,
};

use crate::{
    error::{OsContext, WindowsError},
    win::desktop::Desktop,
};

pub(crate) trait WindowHandler: 'static {
    fn created(&mut self, _hwnd: HWND) -> Result<(), WindowsError> {
        Ok(())
    }

    fn message(&mut self, hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT>;

    fn destroying(&mut self, _hwnd: HWND) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowStyle {
    pub(crate) ex_style: WINDOW_EX_STYLE,
    pub(crate) style: WINDOW_STYLE,
    pub(crate) on_input_desktop: bool,
}

impl WindowStyle {
    pub(crate) const HIDDEN: Self = Self {
        ex_style: WINDOW_EX_STYLE(0),
        style: WS_POPUP,
        on_input_desktop: false,
    };
}

type Handlers = RefCell<Box<dyn WindowHandler>>;

#[derive(Debug)]
pub(crate) struct WindowThread {
    hwnd: usize,
    thread: Option<JoinHandle<()>>,
}

impl WindowThread {
    pub(crate) fn spawn<F, H>(name: &str, style: WindowStyle, make: F) -> Result<Self, WindowsError>
    where
        F: FnOnce() -> Result<H, WindowsError> + Send + 'static,
        H: WindowHandler,
    {
        let (ready, created) = mpsc::channel();
        let thread = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || run(style, make, &ready))
            .map_err(|_| WindowsError::Unavailable("a window thread"))?;
        match created.recv() {
            Ok(Ok(hwnd)) => Ok(Self {
                hwnd,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                thread.join().ok();
                Err(error)
            }
            Err(_) => {
                thread.join().ok();
                Err(WindowsError::Unavailable("a window thread"))
            }
        }
    }

    pub(crate) fn hwnd(&self) -> HWND {
        HWND(std::ptr::with_exposed_provenance_mut(self.hwnd))
    }

    pub(crate) fn post(&self, message: u32, wparam: usize, lparam: isize) {
        unsafe { PostMessageW(Some(self.hwnd()), message, WPARAM(wparam), LPARAM(lparam)) }.ok();
    }
}

impl Drop for WindowThread {
    fn drop(&mut self) {
        self.post(WM_CLOSE, 0, 0);
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

fn run<F, H>(style: WindowStyle, make: F, ready: &mpsc::Sender<Result<usize, WindowsError>>)
where
    F: FnOnce() -> Result<H, WindowsError>,
    H: WindowHandler,
{
    let desktop = match attach_desktop(style) {
        Ok(desktop) => desktop,
        Err(error) => {
            ready.send(Err(error)).ok();
            return;
        }
    };
    let handler = match make() {
        Ok(handler) => handler,
        Err(error) => {
            ready.send(Err(error)).ok();
            return;
        }
    };
    let handlers: Handlers = RefCell::new(Box::new(handler));
    let hwnd = match create_window(style) {
        Ok(hwnd) => hwnd,
        Err(error) => {
            ready.send(Err(error)).ok();
            return;
        }
    };
    let address = std::ptr::from_ref(&handlers).expose_provenance().cast_signed();
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, address) };
    let created = handlers.borrow_mut().created(hwnd);
    if let Err(error) = created {
        unsafe { DestroyWindow(hwnd) }.ok();
        ready.send(Err(error)).ok();
        return;
    }
    ready.send(Ok(hwnd.0.expose_provenance())).ok();
    pump();
    drop(handlers);
    drop(desktop);
}

fn attach_desktop(style: WindowStyle) -> Result<Option<Desktop>, WindowsError> {
    if !style.on_input_desktop {
        return Ok(None);
    }
    let desktop = Desktop::input()?;
    desktop.attach_current_thread()?;
    Ok(Some(desktop))
}

fn create_window(style: WindowStyle) -> Result<HWND, WindowsError> {
    let instance = unsafe { GetModuleHandleW(None) }.os("GetModuleHandleW")?;
    let class = w!("OpenRemoteWindow");
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let description = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance.into(),
        hCursor: cursor,
        lpszClassName: class,
        ..Default::default()
    };
    unsafe { RegisterClassW(&raw const description) };
    unsafe {
        CreateWindowExW(
            style.ex_style,
            class,
            w!("OpenRemote"),
            style.style,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
    .os("CreateWindowExW")
}

fn pump() {
    let mut message = MSG::default();
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
        unsafe {
            TranslateMessage(&raw const message).ok().ok();
            DispatchMessageW(&raw const message);
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let address = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) }.cast_unsigned();
    if address != 0 {
        let handlers = unsafe { &*std::ptr::with_exposed_provenance::<Handlers>(address) };
        if message == WM_DESTROY {
            if let Ok(mut handler) = handlers.try_borrow_mut() {
                handler.destroying(hwnd);
            }
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                PostQuitMessage(0);
            }
            return LRESULT(0);
        }
        if let Ok(mut handler) = handlers.try_borrow_mut()
            && let Some(result) = handler.message(hwnd, message, wparam, lparam)
        {
            return result;
        }
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}
