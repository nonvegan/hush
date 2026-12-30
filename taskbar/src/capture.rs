//! Hears what another process plays, for a picture that moves with it.

use std::mem::ManuallyDrop;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient,
    IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVE_FORMAT_PCM, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{Error, IUnknown, Interface, Ref, Result, implement};

/// Samples a second, of each side.
pub const RATE: u32 = 44_100;
const E_FAIL: windows::core::HRESULT = windows::Win32::Foundation::E_FAIL;
/// How much Windows keeps for us, in steps of 100 nanoseconds.
const ROOM: i64 = 2_000_000;

struct Com(bool);

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: belongs to the call in `hear`. All that needs it was dropped before.
            unsafe { CoUninitialize() };
        }
    }
}

struct Signal(HANDLE);

impl Drop for Signal {
    fn drop(&mut self) {
        // SAFETY: it is ours, and nothing uses it after this.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// Hands over what this process plays, left and right, until `wanted` says no. It is asked at least ten
/// times a second. A Windows that can't pick one process hears everything that this computer plays.
///
/// Blocks, so it needs a thread of its own.
pub fn hear(process: u32, wanted: impl Fn() -> bool, mut heard: impl FnMut(&[[i16; 2]])) -> Result<()> {
    // SAFETY: ended by `Com` after everything below is gone. This thread is only ours.
    let _com = Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 2,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 4,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
    let start = |client: Result<IAudioClient>, more: u32| -> Result<(Signal, IAudioClient, IAudioCaptureClient)> {
        // SAFETY: the format is read during the call. The signal comes first, here and below, so that it is
        // closed last, once the client that sets it is gone.
        unsafe {
            let signal = Signal(CreateEventW(None, false, false, None)?);
            let client = client?;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags | more, ROOM, 0, &format, None)?;
            client.SetEventHandle(signal.0)?;
            let capture = client.GetService::<IAudioCaptureClient>()?;
            client.Start()?;
            Ok((signal, client, capture))
        }
    };
    let more = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    let (signal, client, capture) = start(of(process), 0).or_else(|_| start(all(), more))?;
    let mut quiet = Vec::new();
    while wanted() {
        // SAFETY: each packet is read before it is given back, and is as long as Windows says.
        unsafe {
            if WaitForSingleObject(signal.0, 100) != WAIT_OBJECT_0 {
                continue;
            }
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut about) = (std::ptr::null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut about, None, None)?;
                let count = frames as usize;
                if about & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    quiet.resize(count, [0; 2]);
                    heard(&quiet);
                } else {
                    heard(std::slice::from_raw_parts(data.cast(), count));
                }
                capture.ReleaseBuffer(frames)?;
            }
        }
    }
    // SAFETY: a plain call.
    unsafe { client.Stop() }
}

/// What one process plays, and those that it started.
fn of(process: u32) -> Result<IAudioClient> {
    let wish = Box::into_raw(Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    }));
    let blob = BLOB { cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32, pBlobData: wish.cast() };
    // Never dropped, because that would have Windows free `wish`, which isn't from there.
    let wrapped = Box::into_raw(Box::new(ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 { blob },
            }),
        },
    })));
    let (done, finished) = channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Done(done).into();
    // SAFETY: `wrapped` and `wish` are only freed once Windows is finished with them. If that takes too long or
    // fails, these few bytes stay.
    unsafe {
        let asked = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(wrapped.cast_const().cast()),
            &handler,
        )?;
        finished.recv_timeout(Duration::from_secs(3)).map_err(|_| Error::from(E_FAIL))?;
        drop(Box::from_raw(wrapped));
        drop(Box::from_raw(wish));
        let (mut result, mut found) = (E_FAIL, None::<IUnknown>);
        asked.GetActivateResult(&mut result, &mut found)?;
        result.ok()?;
        found.ok_or(E_FAIL)?.cast()
    }
}

/// Everything that comes out of the device in use.
fn all() -> Result<IAudioClient> {
    // SAFETY: plain calls.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)
    }
}
