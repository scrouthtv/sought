use super::PinchZoomEvent;
use iced::futures::channel::mpsc;
use iced::window;
use objc2_app_kit::{NSEvent, NSEventMask, NSView};
use std::collections::HashMap;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

/// macOS AppKit bridge installing an `NSEvent` local monitor for `NSEventMaskMagnify`.
pub struct MacosGestureBridge {
    windows: Arc<Mutex<HashMap<usize, window::Id>>>,
    _monitor: objc2::rc::Retained<objc2::runtime::AnyObject>,
}

unsafe impl Send for MacosGestureBridge {}
unsafe impl Sync for MacosGestureBridge {}

impl MacosGestureBridge {
    pub fn attach(
        window_id: window::Id,
        ns_view_addr: usize,
    ) -> Result<(Self, mpsc::UnboundedReceiver<PinchZoomEvent>), String> {
        let windows = Arc::new(Mutex::new(HashMap::new()));
        let (event_tx, event_rx) = mpsc::unbounded();

        if let Some(ns_win_addr) = ns_window_for_view(ns_view_addr) {
            windows.lock().unwrap().insert(ns_win_addr, window_id);
        }

        let windows_cb = Arc::clone(&windows);
        let block = block2::RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            unsafe {
                let ev = event.as_ref();
                if let Some(mtm) = objc2::MainThreadMarker::new()
                    && let Some(win) = ev.window(mtm)
                {
                    let win_addr = &*win as *const _ as usize;
                    if let Ok(map) = windows_cb.lock()
                        && let Some(&window_id) = map.get(&win_addr)
                    {
                        let factor = (1.0 + ev.magnification()) as f32;
                        if factor.is_finite() && factor > 0.0 {
                            let _ = event_tx.unbounded_send(PinchZoomEvent {
                                window_id,
                                factor: factor.clamp(0.5, 2.0),
                            });
                        }
                    }
                }
            }
            event.as_ptr()
        });

        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::Magnify, &block)
        }
        .ok_or_else(|| "addLocalMonitorForEventsMatchingMask failed".to_string())?;

        Ok((
            Self {
                windows,
                _monitor: monitor,
            },
            event_rx,
        ))
    }

    pub fn register_view(&self, window_id: window::Id, ns_view_addr: usize) {
        if let Some(ns_win_addr) = ns_window_for_view(ns_view_addr)
            && let Ok(mut map) = self.windows.lock()
        {
            map.insert(ns_win_addr, window_id);
        }
    }

    pub fn unregister_window(&self, window_id: window::Id) {
        if let Ok(mut map) = self.windows.lock() {
            map.retain(|_, &mut w| w != window_id);
        }
    }
}

fn ns_window_for_view(ns_view_addr: usize) -> Option<usize> {
    if ns_view_addr == 0 {
        return None;
    }
    unsafe {
        let view = &*(ns_view_addr as *const NSView);
        let win = view.window()?;
        Some(&*win as *const _ as usize)
    }
}
