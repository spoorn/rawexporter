//! Asking Windows not to throttle a thread that runs LaMa.

use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadInformation, THREAD_POWER_THROTTLING_CURRENT_VERSION,
    THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE, ThreadPowerThrottling,
};

/// Asks Windows never to slow the thread it's called on down to save power, as it may the threads
/// of an app whose window isn't in front: a fill is waited for. A Windows that can't be asked
/// refuses, and the thread goes on as it was.
pub fn not_throttled() {
    let state = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: the state is plain data, given with its size, for the thread this runs on, whose
    // pseudo handle needs no closing.
    unsafe {
        SetThreadInformation(
            GetCurrentThread(),
            ThreadPowerThrottling,
            (&raw const state).cast(),
            size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
        );
    }
}
