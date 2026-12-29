//! Puts the hooks of a library into the program.

use std::collections::BTreeMap;

use clr_profiler_il::compress_data;
use clr_profiler_sys::{
    COR_PRF_MONITOR, COR_PRF_REJIT_FLAGS, CorElementType, ICorProfilerInfo10, IUnknown, ModuleID,
    ULONG, mdMethodDef,
};
use thiserror::Error;

use crate::body::{Call, add_calls};
use crate::hook::Hook;
use crate::metadata::{self, CsType, Method, Program};
use crate::runtime::{CallError, check, query};

/// The reasons why a library can't be used.
#[derive(Debug, Error)]
pub(crate) enum InstallError {
    #[error(transparent)]
    Runtime(#[from] CallError),
    #[error("{}", .0.join("\n"))]
    Hooks(Vec<String>),
    #[error("{target}: the method can't be changed: {source}")]
    Body {
        target: &'static str,
        source: clr_profiler_il::Error,
    },
}

/// The reasons why a hook can't be used.
#[derive(Debug, Error)]
enum HookError {
    #[error("there is no colon between the class and the method")]
    Colon,
    #[error("the program has loaded no assembly with the class {0}")]
    NoClass(String),
    #[error("several assemblies have the class, so put one of them and `!` in front of it: {0}")]
    SeveralClasses(String),
    #[error("the class has no method {0} of its own")]
    NoMethod(String),
    #[error("the hook takes ({hook}), but the method takes ({method})")]
    Parameters { hook: String, method: String },
    #[error("the hook fits several overloads: ({0})")]
    SeveralMethods(String),
    #[error("the method has no .NET code to change, like all abstract and native methods")]
    NoCode,
    #[error(transparent)]
    Metadata(#[from] metadata::Error),
}

/// Hooks with the new code of their methods.
pub(crate) struct Installation {
    runtime: ICorProfilerInfo10,
    methods: BTreeMap<(ModuleID, mdMethodDef), HookedMethod>,
}

/// A method with its new code.
pub(crate) struct HookedMethod {
    pub(crate) target: &'static str,
    pub(crate) code: Vec<u8>,
}

// SAFETY: The runtime lets every thread use its interface.
unsafe impl Send for Installation {}
// SAFETY: The runtime lets every thread use its interface.
unsafe impl Sync for Installation {}

impl Installation {
    /// Checks all hooks and prepares the code of their methods, which the program doesn't use yet.
    pub(crate) fn new(runtime: &IUnknown, hooks: &'static [Hook]) -> Result<Self, InstallError> {
        let program = Program::open(query("QueryInterface", runtime)?)?;
        let mut targets = BTreeMap::new();
        let mut problems = Vec::new();
        for hook in hooks {
            match find_method(hook, &program) {
                Ok(method) => targets
                    .entry((method.module.id, method.token))
                    .or_insert_with(|| (method, Vec::new()))
                    .1
                    .push(hook),
                Err(error) => problems.push(format!("{}: {error}", hook.target)),
            }
        }
        if !problems.is_empty() {
            return Err(InstallError::Hooks(problems));
        }
        let methods = targets
            .into_iter()
            .map(|(id, (method, hooks))| Ok((id, HookedMethod::new(&program, &method, &hooks)?)))
            .collect::<Result<_, InstallError>>()?;
        let runtime = program.runtime;
        // SAFETY: The interface is alive, and the runtime allows this event after an attach.
        check("SetEventMask", unsafe {
            runtime.SetEventMask(COR_PRF_MONITOR::COR_PRF_ENABLE_REJIT.bits())
        })?;
        Ok(Self { runtime, methods })
    }

    /// Makes the program use the new code from the next call of each method on.
    pub(crate) fn activate(&self) -> Result<(), CallError> {
        let (modules, methods): (Vec<_>, Vec<_>) = self.methods.keys().copied().unzip();
        // SAFETY: Both arrays have this length, and their content is from the runtime.
        check("RequestReJITWithInliners", unsafe {
            self.runtime.RequestReJITWithInliners(
                COR_PRF_REJIT_FLAGS::COR_PRF_REJIT_BLOCK_INLINING.bits(),
                methods.len() as ULONG,
                modules.as_ptr(),
                methods.as_ptr(),
            )
        })
    }

    pub(crate) fn method(&self, module: ModuleID, method: mdMethodDef) -> Option<&HookedMethod> {
        self.methods.get(&(module, method))
    }
}

impl HookedMethod {
    fn new(
        program: &Program,
        method: &Method<'_>,
        hooks: &[&'static Hook],
    ) -> Result<Self, InstallError> {
        let runtime = &program.runtime;
        let calls: Vec<_> = hooks
            .iter()
            .map(|hook| {
                Ok(Call {
                    function: (hook.function)(),
                    signature: method.module.signature_token(runtime, &signature(hook))?,
                    arguments: hook.parameters.len() as u16,
                })
            })
            .collect::<Result<_, CallError>>()?;
        let target = hooks.first().map_or("", |hook| hook.target);
        let code = add_calls(method.code(runtime)?, &calls)
            .map_err(|source| InstallError::Body { target, source })?;
        Ok(Self { target, code })
    }
}

/// Finds the one overload that a hook fits.
fn find_method<'a>(hook: &Hook, program: &'a Program) -> Result<Method<'a>, HookError> {
    let (class_name, name) = hook.target.rsplit_once(':').ok_or(HookError::Colon)?;
    let class = match program.find(class_name)[..] {
        [] => return Err(HookError::NoClass(class_name.to_owned())),
        [class] => class,
        ref classes => {
            let names: Vec<_> = classes.iter().map(|one| &*one.module.assembly).collect();
            return Err(HookError::SeveralClasses(names.join(", ")));
        }
    };
    let mut methods = class.methods(name)?;
    if methods.is_empty() {
        return Err(HookError::NoMethod(name.to_owned()));
    }
    let overloads = describe(&methods);
    methods.retain(|method| fits(hook, method, program));
    let several = describe(&methods);
    let method = methods.pop().ok_or_else(|| {
        let names: Vec<_> = hook.parameters.iter().map(|one| one.name).collect();
        HookError::Parameters {
            hook: names.join(", "),
            method: overloads,
        }
    })?;
    if !methods.is_empty() {
        return Err(HookError::SeveralMethods(several));
    }
    match method.code(&program.runtime) {
        Ok(_) => Ok(method),
        Err(_) => Err(HookError::NoCode),
    }
}

fn describe(methods: &[Method<'_>]) -> String {
    let names: Vec<_> = methods
        .iter()
        .map(|method| method.module.describe_all(&method.parameters))
        .collect();
    names.join(") or (")
}

fn fits(hook: &Hook, method: &Method<'_>, program: &Program) -> bool {
    hook.parameters.len() == method.parameters.len()
        && hook
            .parameters
            .iter()
            .zip(&method.parameters)
            .all(|(rust, cs)| (rust.matches)(CsType::new(program, method.module, cs)))
}

/// Returns the signature of the function behind a hook, as ECMA-335 encodes that of a static method.
fn signature(hook: &Hook) -> Vec<u8> {
    let count = compress_data(hook.parameters.len() as u32)
        .expect("a function should have fewer parameters than fit into 29 bits");
    let mut signature = vec![0];
    signature.extend(count);
    signature.push(CorElementType::ELEMENT_TYPE_VOID.0 as u8);
    signature.extend(hook.parameters.iter().flat_map(|one| one.raw));
    signature
}
