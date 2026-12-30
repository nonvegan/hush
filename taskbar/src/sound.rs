//! What the volume mixer of Windows shows for a program that plays for this one.

use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::core::{HSTRING, Interface, Result};

/// A name and an icon for what another process plays. Windows forgets both once nobody holds on to what
/// they were given to, so they last as long as this does.
pub struct Label {
    name: HSTRING,
    icon: HSTRING,
    held: Vec<(IAudioSessionManager2, IAudioSessionControl2)>,
    ready: bool,
}

impl Label {
    /// With the icon of the program at `icon`.
    pub fn new(name: &str, icon: &str) -> Self {
        // SAFETY: ended in `drop`. That is on the same thread, because the held objects can't leave it.
        let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        // The path, and which of the icons in that file.
        Self { name: name.into(), icon: format!("{icon},0").into(), held: Vec::new(), ready }
    }

    /// Gives both to all that this process plays, on every device. That is nothing before its first
    /// sound.
    pub fn give(&mut self, process: u32) {
        let Ok(found) = sessions(process) else { return };
        for (_, session) in &found {
            // SAFETY: the texts live longer than the calls, which copy them.
            unsafe {
                let _ = session.SetDisplayName(&self.name, std::ptr::null());
                let _ = session.SetIconPath(&self.icon, std::ptr::null());
            }
        }
        // Lets go of the ones from before only now, because they can be the same.
        self.held = found;
    }
}

impl Drop for Label {
    fn drop(&mut self) {
        self.held.clear();
        if self.ready {
            // SAFETY: belongs to the call in `new`, and nothing that needs it is left.
            unsafe { CoUninitialize() };
        }
    }
}

fn sessions(process: u32) -> Result<Vec<(IAudioSessionManager2, IAudioSessionControl2)>> {
    let mut found = Vec::new();
    // SAFETY: Windows counts who uses these objects, and each index is below the count.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for device in 0..devices.GetCount()? {
            // One that was just unplugged must not keep the others from it.
            let Ok(manager) = devices.Item(device).and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
            else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
            for at in 0..sessions.GetCount().unwrap_or(0) {
                let session = sessions.GetSession(at).and_then(|s| s.cast::<IAudioSessionControl2>());
                if let Ok(session) = session
                    && session.GetProcessId() == Ok(process)
                {
                    found.push((manager.clone(), session));
                }
            }
        }
    }
    Ok(found)
}
