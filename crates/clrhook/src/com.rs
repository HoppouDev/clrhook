//! The way into a hook library, made of the COM objects that the runtime expects.

use std::ffi::c_void;
use std::mem::{ManuallyDrop, offset_of};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::{ptr, slice};

use clr_profiler_sys::{
    E_NOINTERFACE, GUID, HRESULT, ICorProfilerCallback3VTable, ICorProfilerCallback11,
    ICorProfilerCallback11VTable, IUnknown, IUnknownVTable, Interface, UINT, ULONG,
};

use crate::install::install;
use crate::report::Report;

const S_OK: HRESULT = 0;
/// The runtime's `CORPROF_E_PROFILER_CANCEL_ACTIVATION`, which makes it unload the library again.
const CANCEL_ACTIVATION: HRESULT = 0x8013_1375_u32.cast_signed();
/// The interface `IClassFactory`, which the runtime asks every library for.
const CLASS_FACTORY: GUID = GUID::parse("00000001-0000-0000-C000-000000000046");

/// The functions of an object, in the order that its interface has them.
#[repr(transparent)]
struct Table<const LEN: usize>([*const (); LEN]);

// SAFETY: The pointers lead to functions, which all threads may share.
unsafe impl<const LEN: usize> Sync for Table<LEN> {}

const SLOT: usize = size_of::<*const ()>();
const CALLBACKS: usize = size_of::<ICorProfilerCallback11VTable>() / SLOT;

/// The object that creates [`PROFILER`], where an object is a pointer to its table.
static FACTORY: &Table<5> = &Table([
    query_interface as *const (),
    count_reference as *const (),
    count_reference as *const (),
    create_instance as *const (),
    ignore as *const (),
]);

/// The object that the runtime calls when something happens in the program.
static PROFILER: &Table<CALLBACKS> = &{
    let mut functions = [ignore as *const (); CALLBACKS];
    functions[offset_of!(IUnknownVTable, QueryInterface) / SLOT] = query_interface as *const ();
    functions[offset_of!(IUnknownVTable, AddRef) / SLOT] = count_reference as *const ();
    functions[offset_of!(IUnknownVTable, Release) / SLOT] = count_reference as *const ();
    functions[offset_of!(ICorProfilerCallback3VTable, InitializeForAttach) / SLOT] =
        initialize_for_attach as *const ();
    Table(functions)
};

/// Hands out the object that creates the profiler.
///
/// # Safety
///
/// `interface` must be readable and `object` writable.
pub unsafe fn class_object(interface: *const GUID, object: *mut *mut c_void) -> HRESULT {
    // SAFETY: The caller guarantees that it is readable.
    if unsafe { interface.read() } != CLASS_FACTORY {
        return E_NOINTERFACE;
    }
    // SAFETY: The caller guarantees that it is writable.
    unsafe { object.write((&raw const FACTORY).cast_mut().cast()) };
    S_OK
}

/// `IClassFactory::CreateInstance`.
unsafe extern "system" fn create_instance(
    _this: *mut c_void,
    _outer: *mut c_void,
    interface: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    let profiler = (&raw const PROFILER).cast_mut().cast();
    // SAFETY: The runtime passes the same arguments to both functions.
    unsafe { query_interface(profiler, interface, object) }
}

/// `IUnknown::QueryInterface` of the profiler, which nobody calls on the factory.
unsafe extern "system" fn query_interface(
    this: *mut c_void,
    interface: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: The runtime passes an interface to read.
    let interface = unsafe { interface.read() };
    let known = ICorProfilerCallback11::is_iid_in_inheritance_chain(&interface);
    let (result, found) = if known {
        (S_OK, this)
    } else {
        (E_NOINTERFACE, ptr::null_mut())
    };
    // SAFETY: The runtime passes room for the object.
    unsafe { object.write(found) };
    result
}

/// `IUnknown::AddRef` and `Release`, which have nothing to count because the objects are static.
extern "system" fn count_reference(_this: *mut c_void) -> ULONG {
    1
}

/// Every function that clrhook has no use for, whatever its arguments are.
extern "system" fn ignore() -> HRESULT {
    S_OK
}

/// `ICorProfilerCallback3::InitializeForAttach`, the only point at which attaching can still fail.
unsafe extern "system" fn initialize_for_attach(
    _this: *mut c_void,
    info: ManuallyDrop<IUnknown>,
    client_data: *const u8,
    len: UINT,
) -> HRESULT {
    let client_data = if len == 0 {
        &[]
    } else {
        // SAFETY: The runtime passes the client data with its length.
        unsafe { slice::from_raw_parts(client_data, len as usize) }
    };
    let report = Report::new(client_data);
    // A bug in here must not end the program, and nothing has changed in it yet.
    let result = catch_unwind(AssertUnwindSafe(|| install(&info)));
    match result {
        Ok(Ok(())) => return S_OK,
        Ok(Err(error)) => report.add(&error),
        Err(_) => report.add(&"clrhook panicked, and the program's stderr says why"),
    }
    CANCEL_ACTIVATION
}

#[cfg(test)]
mod tests {
    use std::fs;

    use clr_profiler_sys::{ICorProfilerCallback2, ICorProfilerCallback3};

    use super::*;

    /// Enters the library as the runtime does.
    fn load() -> ICorProfilerCallback2 {
        let mut factory = ptr::null_mut::<c_void>();
        // SAFETY: Both pointers come from references.
        let result = unsafe { class_object(&CLASS_FACTORY, &mut factory) };
        assert_eq!(result, S_OK);
        let mut profiler = ptr::null_mut::<c_void>();
        // SAFETY: `create_instance` ignores the objects, and the other pointers come from references.
        let result = unsafe {
            create_instance(
                factory,
                ptr::null_mut(),
                &ICorProfilerCallback2::IID,
                &mut profiler,
            )
        };
        assert_eq!(result, S_OK);
        // SAFETY: The factory made an object with this interface.
        unsafe { ManuallyDrop::new(std::mem::transmute::<*mut c_void, IUnknown>(profiler)) }
            .query_interface()
            .unwrap()
    }

    #[test]
    fn offers_every_interface_up_to_the_newest() {
        let profiler = load();
        assert!(profiler.query_interface::<ICorProfilerCallback3>().is_ok());
        assert!(profiler.query_interface::<ICorProfilerCallback11>().is_ok());
        let info = profiler.query_interface::<clr_profiler_sys::ICorProfilerInfo>();
        assert_eq!(info.err(), Some(E_NOINTERFACE));
    }

    #[test]
    fn reports_why_it_can_not_stay() {
        let dir = std::env::temp_dir().join(format!("clrhook-report-{}", std::process::id()));
        fs::write(&dir, "").unwrap();
        let path = dir.to_str().unwrap();
        let profiler = load();
        let runtime = profiler.query_interface::<IUnknown>().unwrap();
        // SAFETY: The path is valid with this length, and the object refuses every wrong interface.
        let result = unsafe {
            initialize_for_attach(
                ptr::null_mut(),
                ManuallyDrop::new(runtime),
                path.as_ptr(),
                path.len().try_into().unwrap(),
            )
        };
        assert_eq!(result, CANCEL_ACTIVATION);
        let report = fs::read_to_string(&dir).unwrap();
        fs::remove_file(&dir).unwrap();
        assert!(report.contains("ICorProfilerInfo10"), "{report}");
    }
}
