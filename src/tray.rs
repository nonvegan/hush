//! The icon next to the clock. Only on Windows so far.

use crate::window::Bell;

#[cfg(windows)]
pub struct Tray {
    /// It goes away with this.
    _icon: tray_icon::TrayIcon,
}

#[cfg(windows)]
impl Tray {
    /// Has to be called on the thread of the window.
    pub fn new(bell: &Bell) -> Option<Self> {
        use crate::ui::Do;
        use crate::window::Signal;
        use std::sync::Arc;
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

        let item = |id: &str, words| MenuItem::with_id(id, words, true, None);
        let line = PredefinedMenuItem::separator;
        let menu = Menu::with_items(&[
            &item("open", "Open Hush"),
            &line(),
            &item("toggle", "Play or pause"),
            &item("next", "Next"),
            &item("previous", "Previous"),
            &line(),
            &item("quit", "Quit"),
        ])
        .ok()?;
        let icon = TrayIconBuilder::new()
            .with_tooltip("Hush")
            .with_icon(picture()?)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        let tell = bell.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            tell.ring(match event.id().as_ref() {
                "open" => Signal::Open,
                "toggle" => Signal::Do(Do::Toggle),
                "next" => Signal::Do(Do::Next),
                "previous" => Signal::Do(Do::Previous),
                "quit" => Signal::Quit,
                _ => return,
            });
        })));
        let tell = bell.clone();
        TrayIconEvent::set_event_handler(Some(move |event| match event {
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => {
                tell.ring(Signal::Open);
            }
            // The menu is about to open. "Play or pause" has to know which of the two.
            TrayIconEvent::Click { button: MouseButton::Right, button_state: MouseButtonState::Down, .. } => {
                tell.ring(Signal::Glance);
            }
            _ => {}
        }));
        Some(Self { _icon: icon })
    }
}

#[cfg(windows)]
fn picture() -> Option<tray_icon::Icon> {
    tray_icon::Icon::from_rgba(crate::icon::rgba(32), 32, 32).ok()
}

#[cfg(not(windows))]
pub struct Tray;

#[cfg(not(windows))]
impl Tray {
    pub fn new(_: &Bell) -> Option<Self> {
        None
    }
}
