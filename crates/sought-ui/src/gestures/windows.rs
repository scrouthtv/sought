use super::{delta_scale, PinchZoomEvent};
use iced::futures::channel::mpsc;
use iced::window;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::Touch::{
    CloseGestureInfoHandle, GetGestureInfo, SetGestureConfig, GESTURECONFIG, GESTUREINFO, GID_ZOOM,
    HGESTUREINFO,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::WM_GESTURE;

const GC_ZOOM: u32 = 0x0000_0001;
const GF_BEGIN: u32 = 0x0000_0001;
const GF_END: u32 = 0x0000_0004;
const SUBCLASS_ID: usize = 0x534F_5547; // "SOUG"

struct SharedWindowsState {
    tx: mpsc::UnboundedSender<PinchZoomEvent>,
    windows: HashMap<isize, (window::Id, Option<u32>)>,
}

fn shared_state() -> &'static OnceLock<Mutex<SharedWindowsState>> {
    static STATE: OnceLock<Mutex<SharedWindowsState>> = OnceLock::new();
    &STATE
}

/// Windows bridge handling `WM_GESTURE` (`GID_ZOOM`) via `SetWindowSubclass`.
/// (Precision Touchpad pinch gestures on Windows 10/11 arrive as `Ctrl+WM_MOUSEWHEEL`,
/// already handled by `PanZoomArea`.)
pub struct WindowsGestureBridge {
    _marker: Arc<()>,
}

impl WindowsGestureBridge {
    pub fn attach(
        window_id: window::Id,
        hwnd: isize,
    ) -> Result<(Self, mpsc::UnboundedReceiver<PinchZoomEvent>), String> {
        let (tx, rx) = mpsc::unbounded();
        let _ = shared_state().set(Mutex::new(SharedWindowsState {
            tx,
            windows: HashMap::new(),
        }));
        let bridge = Self {
            _marker: Arc::new(()),
        };
        bridge.register_hwnd(window_id, hwnd);
        Ok((bridge, rx))
    }

    pub fn register_hwnd(&self, window_id: window::Id, hwnd: isize) {
        if let Some(lock) = shared_state().get()
            && let Ok(mut st) = lock.lock()
        {
            st.windows.insert(hwnd, (window_id, None));
        }
        unsafe {
            let mut cfg = GESTURECONFIG {
                dwID: GID_ZOOM,
                dwWant: GC_ZOOM,
                dwBlock: 0,
            };
            let _ = SetGestureConfig(
                hwnd as HWND,
                0,
                1,
                &mut cfg,
                std::mem::size_of::<GESTURECONFIG>() as u32,
            );
            let _ = SetWindowSubclass(hwnd as HWND, Some(gesture_subclass_proc), SUBCLASS_ID, 0);
        }
    }

    pub fn unregister_window(&self, window_id: window::Id) {
        let mut removed = Vec::new();
        if let Some(lock) = shared_state().get()
            && let Ok(mut st) = lock.lock()
        {
            st.windows.retain(|&hwnd, (w, _)| {
                if *w == window_id {
                    removed.push(hwnd);
                    false
                } else {
                    true
                }
            });
        }
        for hwnd in removed {
            unsafe {
                let _ = RemoveWindowSubclass(hwnd as HWND, Some(gesture_subclass_proc), SUBCLASS_ID);
            }
        }
    }
}

unsafe extern "system" fn gesture_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid_subclass: usize,
    _ref_data: usize,
) -> LRESULT {
    if msg == WM_GESTURE {
        let mut gi: GESTUREINFO = unsafe { std::mem::zeroed() };
        gi.cbSize = std::mem::size_of::<GESTUREINFO>() as u32;
        if unsafe { GetGestureInfo(lparam as HGESTUREINFO, &mut gi) } != 0 && gi.dwID == GID_ZOOM {
            let dist = gi.ullArguments as u32;
            if let Some(lock) = shared_state().get()
                && let Ok(mut st) = lock.lock()
                && let Some((window_id, last_dist)) = st.windows.get_mut(&(hwnd as isize))
            {
                let win_id = *window_id;
                if gi.dwFlags & GF_BEGIN != 0 {
                    *last_dist = Some(dist);
                } else if gi.dwFlags & GF_END != 0 {
                    *last_dist = None;
                } else if let Some(prev) = *last_dist
                    && let Some(factor) = delta_scale(prev as f64, dist as f64)
                {
                    *last_dist = Some(dist);
                    let _ = st.tx.unbounded_send(PinchZoomEvent {
                        window_id: win_id,
                        factor,
                    });
                }
            }
            unsafe {
                let _ = CloseGestureInfoHandle(lparam as HGESTUREINFO);
            }
            return 0;
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
