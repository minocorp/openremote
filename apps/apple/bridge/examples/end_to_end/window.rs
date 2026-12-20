use std::sync::mpsc::{Receiver, TryRecvError};

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEventMask, NSView, NSViewController, NSWindow,
};
use objc2_foundation::{NSDate, NSPoint, NSSize, NSString};
use objc2_quartz_core::CAMetalLayer;
use openremote_media::{Size, Surface};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
const TICK_S: f64 = 1.0 / 60.0;
const DEFAULT_MODE: &str = "kCFRunLoopDefaultMode";
const ORIGIN: f64 = 80.0;

#[derive(Debug)]
pub(crate) struct Window {
    app: Retained<NSApplication>,
    frame: Retained<NSWindow>,
    layer: Retained<CAMetalLayer>,
}

impl Window {
    pub(crate) fn open(scale_milli: u32) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        app.finishLaunching();
        let layer = CAMetalLayer::new();
        layer.setContentsScale(f64::from(scale_milli) / 1_000.0);
        let view = NSView::new(mtm);
        view.setFrameSize(NSSize::new(f64::from(WIDTH), f64::from(HEIGHT)));
        view.setWantsLayer(true);
        view.setLayer(Some(&layer));
        let controller = NSViewController::new(mtm);
        controller.setView(&view);
        let window = NSWindow::windowWithContentViewController(&controller);
        window.setFrameOrigin(NSPoint::new(ORIGIN, ORIGIN));
        window.makeKeyAndOrderFront(None);
        app.activate();
        Some(Self {
            app,
            frame: window,
            layer,
        })
    }

    pub(crate) fn surface(&self, scale_milli: u32) -> Surface {
        Surface {
            handle: Retained::as_ptr(&self.layer).expose_provenance(),
            size: Size::new(WIDTH * scale_milli / 1_000, HEIGHT * scale_milli / 1_000),
            scale_milli,
        }
    }

    pub(crate) fn run_until<T>(&self, finished: &Receiver<T>) -> Option<T> {
        let mut tick = 0_u64;
        loop {
            match finished.try_recv() {
                Ok(value) => return Some(value),
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => {}
            }
            let until = NSDate::dateWithTimeIntervalSinceNow(TICK_S);
            let mode = NSString::from_str(DEFAULT_MODE);
            if let Some(event) = self.app.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(&until),
                &mode,
                true,
            ) {
                self.app.sendEvent(&event);
            }
            tick += 1;
            self.frame
                .setTitle(&NSString::from_str(&format!("OpenRemote end to end {tick}")));
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.frame.orderOut(None);
    }
}
