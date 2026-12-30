//! The buttons below the preview of a window on the Windows taskbar, and a name in the volume mixer.
//!
//! No library that Hush uses can do these, so this part calls Windows directly, which Rust can't check.
//! It is apart from the rest and as small as possible, so that the rest can go on forbidding that.
#![cfg(windows)]

pub mod capture;
pub mod sound;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass, THB_FLAGS, THB_ICON, THB_TOOLTIP,
    THBF_DISABLED, THBF_ENABLED, THBN_CLICKED, THUMBBUTTON, TaskbarList,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, GetSystemMetrics, HICON, ICONINFO, RegisterWindowMessageW, SM_CXSMICON,
    WM_COMMAND, WM_NCDESTROY, WM_SETTINGCHANGE,
};
use windows::core::w;

/// Tells our listener on the window apart from those of others.
const OURS: usize = 0x4875_7368;
/// Windows has room for no more.
const MOST: usize = 7;

pub struct Button<'a> {
    pub tip: &'a str,
    pub enabled: bool,
    /// Its icon as RGBA, as wide as high. Best at the size that [`size`] tells.
    pub picture: &'a [u8],
}

/// How many pixels wide and high Windows wants the icons.
pub fn size() -> u32 {
    // SAFETY: only reads a number.
    unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 128) as u32
}

struct Icon(HICON);

impl Icon {
    fn new(rgba: &[u8]) -> Option<Self> {
        let size = (rgba.len() / 4).isqrt();
        if size == 0 || size > 256 || size * size * 4 != rgba.len() {
            return None;
        }
        let bgra: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, a]| [b, g, r, a]).collect();
        // Each row of the mask is a whole number of 16 bit words. The transparency makes it unnecessary.
        let mask = vec![0u8; size.div_ceil(16) * 2 * size];
        let side = size as i32;
        // SAFETY: both arrays are as large as Windows reads for these sizes, and it copies them. The
        // icon has copies of both bitmaps, so they go right away.
        unsafe {
            let mask = CreateBitmap(side, side, 1, 1, Some(mask.as_ptr().cast()));
            let colour = CreateBitmap(side, side, 1, 32, Some(bgra.as_ptr().cast()));
            let info = ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: colour, ..Default::default() };
            let icon = CreateIconIndirect(&info);
            let _ = DeleteObject(mask.into());
            let _ = DeleteObject(colour.into());
            icon.ok().map(Self)
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: it is ours, and nothing uses it after this.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

struct State {
    window: HWND,
    list: ITaskbarList3,
    /// The message that the taskbar has a new button for the window.
    created: u32,
    pressed: Box<dyn Fn(usize)>,
    buttons: RefCell<Vec<THUMBBUTTON>>,
    icons: RefCell<Vec<Icon>>,
    changed: Cell<bool>,
}

impl State {
    /// Replaces the buttons. Returns the icons of the old ones, which Windows may still show.
    fn take(&self, buttons: &[Button<'_>]) -> Vec<Icon> {
        let mut icons = vec![];
        let mut list = vec![];
        for (id, button) in buttons.iter().take(MOST).enumerate() {
            let mut one = THUMBBUTTON {
                dwMask: THB_TOOLTIP | THB_FLAGS,
                iId: id as u32,
                dwFlags: if button.enabled { THBF_ENABLED } else { THBF_DISABLED },
                ..Default::default()
            };
            if let Some(icon) = Icon::new(button.picture) {
                one.dwMask |= THB_ICON;
                one.hIcon = icon.0;
                icons.push(icon);
            }
            // The last place stays zero, which ends the text.
            let room = one.szTip.len() - 1;
            for (to, from) in one.szTip[..room].iter_mut().zip(button.tip.encode_utf16()) {
                *to = from;
            }
            list.push(one);
        }
        self.buttons.replace(list);
        self.icons.replace(icons)
    }

    /// They can be added once to each button on the taskbar, and then only be changed.
    fn show(&self, add: bool) {
        // A copy, because Windows may send us a message before it returns.
        let buttons = self.buttons.borrow().clone();
        // SAFETY: the list and its icons are there until this returns.
        unsafe {
            if add {
                let _ = self.list.ThumbBarAddButtons(self.window, &buttons);
            }
            let _ = self.list.ThumbBarUpdateButtons(self.window, &buttons);
        }
    }
}

/// The buttons. They stop working when this is dropped.
pub struct Toolbar(Rc<State>);

impl Toolbar {
    /// Has to be called on the thread of the window, otherwise there is none. `pressed` is told the
    /// place of the button in the list.
    pub fn new(window: isize, buttons: &[Button<'_>], pressed: impl Fn(usize) + 'static) -> Option<Self> {
        let window = HWND(window as *mut std::ffi::c_void);
        // SAFETY: plain calls. Without COM on this thread the first one fails.
        let (list, created) = unsafe {
            let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok()?;
            list.HrInit().ok()?;
            (list, RegisterWindowMessageW(w!("TaskbarButtonCreated")))
        };
        let state = Rc::new(State {
            window,
            list,
            created,
            pressed: Box::new(pressed),
            buttons: RefCell::default(),
            icons: RefCell::default(),
            changed: Cell::new(false),
        });
        state.take(buttons);
        let held = Rc::into_raw(state.clone());
        // SAFETY: Windows checks the window and that this is its thread. `held` counts as one owner,
        // until the listener is removed.
        unsafe {
            if !SetWindowSubclass(window, Some(hear), OURS, held as usize).as_bool() {
                drop(Rc::from_raw(held));
                return None;
            }
        }
        state.show(true);
        Some(Self(state))
    }

    pub fn set(&self, buttons: &[Button<'_>]) {
        let old = self.0.take(buttons);
        self.0.show(false);
        drop(old);
    }

    /// Whether settings of Windows, such as its colours, changed since this was asked last.
    pub fn changed(&self) -> bool {
        self.0.changed.take()
    }
}

impl Drop for Toolbar {
    fn drop(&mut self) {
        // SAFETY: if it was still there, nobody else gives back what the listener held.
        unsafe {
            if RemoveWindowSubclass(self.0.window, Some(hear), OURS).as_bool() {
                drop(Rc::from_raw(Rc::as_ptr(&self.0)));
            }
        }
    }
}

/// Hears every message to the window before the window does.
unsafe extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, held: usize) -> LRESULT {
    let held = held as *const State;
    // SAFETY: `held` comes from `Rc::into_raw` and is only given back together with the listener,
    // here or in `drop`, both on this thread.
    unsafe {
        if message == WM_NCDESTROY {
            if RemoveWindowSubclass(window, Some(hear), OURS).as_bool() {
                drop(Rc::from_raw(held));
            }
            return DefSubclassProc(window, message, w, l);
        }
        // Another owner, in case the toolbar is dropped while this runs.
        Rc::increment_strong_count(held);
        let state = Rc::from_raw(held);
        if message == WM_COMMAND && (w.0 >> 16) & 0xffff == THBN_CLICKED as usize {
            (state.pressed)(w.0 & 0xffff);
            return LRESULT(0);
        }
        if message == WM_SETTINGCHANGE {
            state.changed.set(true);
        } else if message == state.created && message != 0 {
            state.show(true);
        }
        DefSubclassProc(window, message, w, l)
    }
}
