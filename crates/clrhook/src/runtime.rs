//! Calls into the runtime, with failures as errors.

use std::ptr::{self, NonNull};

use clr_profiler_sys::{AbiTransferable, HRESULT, ICorProfilerInfo10, IUnknown, Interface};
use thiserror::Error;

/// The error `E_POINTER`, for an object that should be there.
const NO_OBJECT: HRESULT = 0x8000_4003_u32.cast_signed();

/// A call that failed.
#[derive(Debug, Error)]
#[error("the runtime refused {call} with error {code:#010x}")]
pub(crate) struct CallError {
    call: &'static str,
    code: HRESULT,
}

/// Turns the result of `call` into an error if it has failed.
pub(crate) fn check(call: &'static str, code: HRESULT) -> Result<(), CallError> {
    if code < 0 {
        return Err(CallError { call, code });
    }
    Ok(())
}

/// Returns another interface of an object that `call` is about.
pub(crate) fn query<I: Interface>(
    call: &'static str,
    object: &impl Interface,
) -> Result<I, CallError> {
    object
        .query_interface()
        .map_err(|code| CallError { call, code })
}

/// Takes over the object that `call` has returned.
///
/// # Safety
///
/// `object` must be null or an object that the caller has to release.
pub(crate) unsafe fn own<I: Interface>(
    call: &'static str,
    object: *mut IUnknown,
) -> Result<I, CallError> {
    let object = NonNull::new(object.cast()).ok_or(CallError {
        call,
        code: NO_OBJECT,
    })?;
    // SAFETY: The caller hands over the object, which every interface makes an `IUnknown`.
    let object = unsafe { IUnknown::from_abi(object) };
    query(call, &object)
}

/// Makes the current thread one that may load classes, which the thread of an attach isn't at first.
///
/// The runtime does so for every request, even for this one to take back a change of no method.
pub(crate) fn enter(runtime: &ICorProfilerInfo10) -> Result<(), CallError> {
    // SAFETY: Both arrays have one item, and the call may leave out the results.
    check("RequestRevert", unsafe {
        runtime.RequestRevert(1, &0, &0, ptr::null_mut())
    })?;
    let mut thread = 0;
    // SAFETY: There is room for the thread, without which the call fails.
    check("GetCurrentThreadID", unsafe {
        runtime.GetCurrentThreadID(&mut thread)
    })
}
