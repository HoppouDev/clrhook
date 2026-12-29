//! Calls into the runtime, with failures as errors.

use std::ptr::NonNull;

use clr_profiler_sys::{AbiTransferable, HRESULT, IUnknown, Interface};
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
