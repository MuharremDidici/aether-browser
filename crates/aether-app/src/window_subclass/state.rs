#[cfg(target_os = "windows")]
use super::geometry::{FullscreenMonitorRect, MaxButtonRect};
use crate::events::UserEvent;
use crate::window_manager::WindowManagerState;
#[cfg(target_os = "windows")]
use std::cell::Cell;
use std::cell::RefCell;
#[cfg(target_os = "windows")]
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};
use tao::event_loop::EventLoopProxy;

#[cfg(target_os = "windows")]
#[derive(Debug, Clone, Copy)]
pub(super) struct FullscreenWindowRecord {
    pub(super) rect: FullscreenMonitorRect,
    pub(super) saved_style: Option<i32>,
}

pub(super) static PENDING_CLEAR_SINGLE_TAB_DRAG_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn consume_pending_single_tab_drag_clear_hwnd() -> Option<isize> {
    let raw = PENDING_CLEAR_SINGLE_TAB_DRAG_HWND.swap(0, Ordering::AcqRel);
    (raw != 0).then_some(raw)
}

pub fn reset_pending_single_tab_drag_clear() {
    PENDING_CLEAR_SINGLE_TAB_DRAG_HWND.store(0, Ordering::Release);
}

thread_local! {
    pub(super) static ACTIVE_WIN_MGR: RefCell<Option<Rc<RefCell<WindowManagerState>>>> = const { RefCell::new(None) };
    pub(super) static GLOBAL_EVENT_PROXY: RefCell<Option<EventLoopProxy<UserEvent>>> = const { RefCell::new(None) };
    #[cfg(target_os = "windows")]
    pub(super) static FULLSCREEN_STATE: RefCell<HashMap<isize, FullscreenWindowRecord>> = RefCell::new(HashMap::new());
    #[cfg(target_os = "windows")]
    pub(super) static MAX_BUTTON_RECTS: RefCell<HashMap<isize, Option<MaxButtonRect>>> = RefCell::new(HashMap::new());
    #[cfg(target_os = "windows")]
    pub(super) static IN_SIZEMOVE_HWNDS: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
    #[cfg(target_os = "windows")]
    pub(super) static CANCELLED_SIZEMOVE_HWNDS: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
    #[cfg(target_os = "windows")]
    pub(super) static WINDOW_BG_BRUSHES: RefCell<HashMap<isize, (u32, isize)>> = RefCell::new(HashMap::new());
    #[cfg(target_os = "windows")]
    pub(super) static STARTING_NATIVE_DRAG: Cell<bool> = const { Cell::new(false) };
    #[cfg(target_os = "windows")]
    pub(super) static PENDING_DRAG_START_HWND: Cell<isize> = const { Cell::new(0) };
    #[cfg(target_os = "windows")]
    pub(super) static GLOBAL_HOTKEY_OWNER_HWND: Cell<isize> = const { Cell::new(0) };
}

pub fn register_active_window_manager(mgr: Rc<RefCell<WindowManagerState>>) {
    let proxy = mgr.borrow().proxy.clone();
    GLOBAL_EVENT_PROXY.with(|slot| {
        *slot.borrow_mut() = Some(proxy);
    });
    ACTIVE_WIN_MGR.with(|slot| {
        *slot.borrow_mut() = Some(mgr);
    });
}
