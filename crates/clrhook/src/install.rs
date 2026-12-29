//! Puts the hooks of a library into the program.

use clr_profiler_sys::{COR_PRF_MONITOR, HRESULT, ICorProfilerInfo10, IUnknown, Interface};
use thiserror::Error;

/// A call into the runtime that failed.
#[derive(Debug, Error)]
#[error("the runtime refused {call} with error {code:#010x}")]
pub(crate) struct CallError {
    call: &'static str,
    code: HRESULT,
}

/// Turns the result of `call` into an error if it has failed.
fn check(call: &'static str, code: HRESULT) -> Result<(), CallError> {
    if code < 0 {
        return Err(CallError { call, code });
    }
    Ok(())
}

/// Prepares the runtime for hooks.
pub(crate) fn install(runtime: &IUnknown) -> Result<(), CallError> {
    let info: ICorProfilerInfo10 = runtime.query_interface().map_err(|code| CallError {
        call: "ICorProfilerInfo10",
        code,
    })?;
    // SAFETY: The interface is alive, and the runtime allows this event after an attach.
    check("SetEventMask", unsafe {
        info.SetEventMask(COR_PRF_MONITOR::COR_PRF_ENABLE_REJIT.bits())
    })
}
