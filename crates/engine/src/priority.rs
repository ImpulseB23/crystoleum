//! Keeps the recorder on time while the rest of the PC is busy.

use std::sync::Once;

use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH, D3DKMTSetProcessSchedulingPriorityClass,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::Threading::{
    AVRT_PRIORITY_HIGH, AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
    AvSetMmThreadPriority, GetCurrentProcess,
};
use windows::core::w;

/// What a thread does that can't wait.
pub(crate) enum Work {
    Video,
    Sound,
}

/// A thread's place among the ones Windows runs ahead of ordinary work because they carry
/// picture or sound. Given back when dropped.
pub(crate) struct OnTime(Option<HANDLE>);

impl OnTime {
    /// Asks for it for the calling thread. Without it the thread still runs, only no sooner
    /// than anything else.
    pub(crate) fn enter(work: Work) -> Self {
        let task = match work {
            Work::Video => w!("Capture"),
            Work::Sound => w!("Pro Audio"),
        };
        let mut index = 0;
        match unsafe { AvSetMmThreadCharacteristicsW(task, &mut index) } {
            Ok(handle) => {
                if let Err(e) = unsafe { AvSetMmThreadPriority(handle, AVRT_PRIORITY_HIGH) } {
                    log::warn!("thread priority not raised: {}", e.message());
                }
                Self(Some(handle))
            }
            Err(e) => {
                log::warn!("thread not scheduled as media: {}", e.message());
                Self(None)
            }
        }
    }
}

impl Drop for OnTime {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
        }
    }
}

/// Puts the app's work on the graphics card ahead of a game's. A game that takes all of the
/// card otherwise leaves capturing and encoding waiting for a turn, which shows as frames that
/// never arrive.
pub(crate) fn gpu(device: &IDXGIDevice) {
    static PROCESS: Once = Once::new();
    PROCESS.call_once(|| {
        // One below the top: at "realtime" some drivers stop encoding altogether.
        let status = unsafe {
            D3DKMTSetProcessSchedulingPriorityClass(
                GetCurrentProcess(),
                D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH,
            )
        };
        if status.is_err() {
            log::warn!("graphics priority not raised: {:#x}", status.0);
        } else {
            log::info!("graphics priority raised");
        }
    });
    // The highest a device may ask for.
    if let Err(e) = unsafe { device.SetGPUThreadPriority(7) } {
        log::warn!("device priority not raised: {}", e.message());
    }
}
