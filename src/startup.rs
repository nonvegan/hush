//! Starting together with Windows: one entry in the list that Task Manager shows too.

/// Starts Hush as an icon, without its window.
pub const BACKGROUND: &str = "--background";

#[cfg(windows)]
mod list {
    use windows_registry::CURRENT_USER;

    const NAME: &str = "Hush";
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    /// Where Task Manager notes that an entry was turned off.
    const SWITCHES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    pub fn on() -> bool {
        let listed = CURRENT_USER.open(RUN).and_then(|list| list.get_string(NAME)).is_ok();
        let switch = CURRENT_USER.open(SWITCHES).and_then(|list| list.get_bytes(NAME)).ok();
        // Odd means off.
        listed && !switch.is_some_and(|b| b.first().is_some_and(|b| b % 2 == 1))
    }

    /// Nothing if that didn't work.
    pub fn turn(on: bool) -> Option<()> {
        // Gone already is fine.
        let _ = CURRENT_USER.options().read().write().open(SWITCHES).and_then(|list| list.remove_value(NAME));
        let list = CURRENT_USER.create(RUN).ok()?;
        if !on {
            return list.remove_value(NAME).ok();
        }
        let program = std::env::current_exe().ok()?;
        list.set_string(NAME, format!("\"{}\" {}", program.display(), super::BACKGROUND)).ok()
    }
}

#[cfg(not(windows))]
mod list {
    pub fn on() -> bool {
        false
    }

    pub fn turn(_: bool) -> Option<()> {
        None
    }
}

pub fn on() -> bool {
    list::on()
}

/// False if that didn't work.
pub fn turn(on: bool) -> bool {
    list::turn(on).is_some()
}
