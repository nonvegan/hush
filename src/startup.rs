//! Starting Hush at login.

/// Starts Hush as an icon, without its window.
pub const BACKGROUND: &str = "--background";

/// Whether an app will still be the same one at the next login. Another disk image can take the place
/// of the one it is on, and macOS runs a downloaded app that nobody moved from a place that changes.
#[cfg(any(test, target_os = "macos"))]
fn stays(app: &std::path::Path) -> bool {
    let passing = |part: &std::ffi::OsStr| ["Volumes", "AppTranslocation"].iter().any(|p| part.eq_ignore_ascii_case(p));
    !app.iter().any(passing)
}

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

#[cfg(target_os = "macos")]
mod list {
    use std::fs;
    use std::path::{Path, PathBuf};

    const LABEL: &str = "io.github.nonvegan.hush.login";

    fn entry() -> Option<PathBuf> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        home.is_absolute().then(|| home.join("Library/LaunchAgents").join(format!("{LABEL}.plist")))
    }

    pub fn on() -> bool {
        entry().is_some_and(|path| path.is_file())
    }

    pub fn turn(on: bool) -> Option<()> {
        let path = entry()?;
        if !on {
            return fs::remove_file(path).ok();
        }
        // Where it really is, also if it was opened through a link.
        let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
        let app = exe.ancestors().nth(3)?;
        if app.extension()? != "app" || !super::stays(app) {
            return None;
        }
        install(&path, app)
    }

    // Ask Launch Services to open this copy once at login. No shell or administrator rights.
    fn install(path: &Path, app: &Path) -> Option<()> {
        let app = app.to_str()?.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let background = super::BACKGROUND;
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>Label</key><string>{LABEL}</string>
    <key>RunAtLoad</key><true/>
    <key>ProgramArguments</key>
    <array>
        <string>/usr/bin/open</string>
        <string>-g</string>
        <string>-j</string>
        <string>{app}</string>
        <string>--args</string>
        <string>{background}</string>
    </array>
</dict>
</plist>
"#
        );
        fs::create_dir_all(path.parent()?).ok()?;
        let temp = path.with_extension(format!("{}.new", std::process::id()));
        use std::io::Write;
        // An attempt that failed may have left one.
        let _ = fs::remove_file(&temp);
        let done = fs::File::create_new(&temp)
            .and_then(|mut file| file.write_all(plist.as_bytes()))
            .and_then(|()| fs::rename(&temp, path));
        if done.is_err() {
            let _ = fs::remove_file(&temp);
        }
        done.ok()
    }

    #[test]
    fn login_opens_the_bundle_hidden() {
        let dir = std::env::temp_dir().join(format!("hush-login-{}", std::process::id()));
        let path = dir.join("login.plist");
        let app = Path::new("/Applications/Music & Audio/Hush.app");
        fs::create_dir_all(&dir).unwrap();
        fs::write(path.with_extension(format!("{}.new", std::process::id())), "left behind").unwrap();
        install(&path, app).unwrap();
        let output = std::process::Command::new("/usr/bin/plutil")
            .args(["-extract", "ProgramArguments", "json", "-o", "-"])
            .arg(&path)
            .output()
            .unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
        assert!(output.status.success());
        let args: Vec<String> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(args, ["/usr/bin/open", "-g", "-j", app.to_str().unwrap(), "--args", "--background"]);
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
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

#[cfg(test)]
mod tests {
    use super::stays;
    use std::path::Path;

    #[test]
    fn only_an_app_that_stays_starts_at_login() {
        for app in ["/Applications/Hush.app", "/Applications/Music & Audio/Hush.app", "/Users/a/Applications/Hush.app"]
        {
            assert!(stays(Path::new(app)), "{app}");
        }
        for app in [
            "/Volumes/Hush/Hush.app",
            "/volumes/Hush/Hush.app",
            "/System/Volumes/Data/Volumes/Hush/Hush.app",
            "/private/var/folders/x/T/AppTranslocation/0F0F/d/Hush.app",
        ] {
            assert!(!stays(Path::new(app)), "{app}");
        }
    }
}
