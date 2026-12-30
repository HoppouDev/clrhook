//! Puts the hooks of a library into the program.

use std::collections::BTreeMap;

use clr_profiler_il::{Instruction, MethodHeader, compress_data};
use clr_profiler_sys::{
    COR_PRF_MONITOR, COR_PRF_REJIT_FLAGS, CorElementType, ICorProfilerInfo10, IUnknown, ModuleID,
    ULONG, mdMethodDef,
};
use thiserror::Error;

use crate::body::{Call, ResultLocal, add_calls, has_tail_call};
use crate::hook::{Hook, Parameter};
use crate::layout::Layouts;
use crate::make::{self, Kind, MakeError};
use crate::metadata::{self, ClassError, CsType, Method, Program};
use crate::object::{OBJECT, STRING_LEN, STRING_TEXT};
use crate::runtime::{CallError, check, enter, query};
use crate::types::ADDRESS;

/// The reasons why a library can't be used.
#[derive(Debug, Error)]
pub(crate) enum InstallError {
    #[error(transparent)]
    Runtime(#[from] CallError),
    #[error("clrhook doesn't know how this version of .NET keeps strings")]
    Strings,
    #[error("{}", .0.join("\n"))]
    Hooks(Vec<String>),
    #[error("{target}: the method can't be changed: {source}")]
    Body {
        target: &'static str,
        source: MakeError,
    },
}

/// The reasons why a hook can't be used.
#[derive(Debug, Error)]
enum HookError {
    #[error("there is no colon between the class and the method")]
    Colon,
    #[error("the class has no method {0} of its own")]
    NoMethod(String),
    #[error("the hook takes ({0}), but the method takes ({1})")]
    Before(String, String),
    #[error(
        "the hook takes ({0}), but after the method it takes ({1}) and can only change the result"
    )]
    After(String, String),
    #[error("the hook fits several overloads: ({0})")]
    SeveralMethods(String),
    #[error("the method has no .NET code to change, like all abstract and native methods")]
    NoCode,
    #[error("the hook returns {0}, which isn't possible for a method that returns {1}")]
    Skip(&'static str, String),
    #[error("`after` isn't possible for methods with tail calls")]
    TailCall,
    #[error("{0} isn't possible for runtime-async methods")]
    RuntimeAsync(&'static str),
    #[error(transparent)]
    Class(#[from] ClassError),
    #[error(transparent)]
    Metadata(#[from] metadata::Error),
    #[error(transparent)]
    Make(#[from] MakeError),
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
        // SAFETY: The interface is alive, and the runtime allows this event after an attach.
        check("SetEventMask", unsafe {
            program
                .runtime
                .SetEventMask(COR_PRF_MONITOR::COR_PRF_ENABLE_REJIT.bits())
        })?;
        enter(&program.runtime)?;
        check_strings(&program.runtime)?;
        let targets = find_methods(hooks, &program)?;
        let methods = targets
            .into_iter()
            .map(|(id, (method, hooks))| Ok((id, HookedMethod::new(&program, &method, &hooks)?)))
            .collect::<Result<_, InstallError>>()?;
        Ok(Self {
            runtime: program.runtime,
            methods,
        })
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
        let target = hooks.first().map_or("", |hook| hook.target);
        let code = new_code(program, method, hooks)
            .map_err(|source| InstallError::Body { target, source })?;
        Ok(Self { target, code })
    }
}

/// Returns the code of a method with the calls of its hooks.
fn new_code(
    program: &Program,
    method: &Method<'_>,
    hooks: &[&'static Hook],
) -> Result<Vec<u8>, MakeError> {
    let code = method.code(&program.runtime);
    let code = code.map_err(metadata::Error::from)?;
    let (after, before): (Vec<&Hook>, Vec<&Hook>) = hooks.iter().partition(|hook| hook.after);
    let result = CsType::new(program, method.class.module, &method.result);
    let needs_local = !after.is_empty() || before.iter().any(|hook| hook.skip.is_some());
    if !needs_local || result.keyword() == Some("void") {
        let calls = |hooks: Vec<&Hook>| -> Result<Vec<_>, MakeError> {
            let calls = hooks.iter().map(|hook| call(hook, method, program, 0, 0));
            calls.collect()
        };
        let code = add_calls(code, &calls(before)?, &calls(after)?, None);
        return Ok(code.map_err(metadata::Error::from)?);
    }
    // The JIT would trust a more precise type and leave out the check of what a hook puts there.
    let own = if result.is_object() {
        OBJECT
    } else {
        method.result_signature
    };
    // Each hook that has the method make its result also gets a variable for what that needs.
    let mut added = vec![own.to_vec()];
    for hook in before.iter().chain(&after) {
        added.push(variable(hook, method, program)?);
    }
    let locals = MethodHeader::parse(code).map_err(metadata::Error::from)?;
    let locals = locals.local_var_sig_tok();
    let runtime = &program.runtime;
    let module = method.class.module;
    let (index, locals) = module.add_locals(runtime, locals, &added)?;
    let mut variables = index + 1..;
    let mut calls = |hooks: Vec<&Hook>| -> Result<Vec<_>, MakeError> {
        let calls = hooks.iter().zip(&mut variables);
        calls
            .map(|(hook, variable)| call(hook, method, program, index, variable))
            .collect()
    };
    let (before, after) = (calls(before)?, calls(after)?);
    let code = add_calls(code, &before, &after, Some(ResultLocal { index, locals }));
    Ok(code.map_err(metadata::Error::from)?)
}

/// Returns the type of the variable in which a hook leaves what the method needs to make its result.
fn variable(hook: &Hook, method: &Method<'_>, program: &Program) -> Result<Vec<u8>, MakeError> {
    let result = CsType::new(program, method.class.module, &method.result);
    let kind = hook.skip.map_or(Kind::Run, |skip| skip.kind);
    Ok(kind.variable(result, method.class, program)?.signature)
}

/// Where a method has what it hands over.
#[derive(Clone, Copy)]
enum Source {
    Result,
    Argument(u16),
}

/// The methods to change, each with its hooks.
type Targets<'a> = BTreeMap<(ModuleID, mdMethodDef), (Method<'a>, Vec<&'static Hook>)>;

/// Finds the methods of all hooks, and everything that is wrong with the hooks and their types.
fn find_methods<'a>(
    hooks: &'static [Hook],
    program: &'a Program,
) -> Result<Targets<'a>, InstallError> {
    let mut targets = Targets::new();
    let mut problems = Vec::new();
    let mut layouts = Layouts::new(program);
    for hook in hooks {
        for parameter in hook.parameters {
            (parameter.prepare)(&mut layouts);
        }
        if let Some(skip) = hook.skip {
            (skip.prepare)(&mut layouts);
        }
        match find_method(hook, program) {
            Ok(method) => {
                let id = (method.class.module.id, method.token);
                let (_, hooks) = targets.entry(id).or_insert_with(|| (method, Vec::new()));
                hooks.push(hook);
            }
            Err(error) => problems.push(format!("{}: {error}", hook.target)),
        }
    }
    problems.append(&mut layouts.problems);
    if problems.is_empty() {
        Ok(targets)
    } else {
        Err(InstallError::Hooks(problems))
    }
}

/// Finds the one overload that a hook fits.
fn find_method<'a>(hook: &Hook, program: &'a Program) -> Result<Method<'a>, HookError> {
    let (class_name, name) = hook.target.rsplit_once(':').ok_or(HookError::Colon)?;
    let class = program.find(class_name)?;
    let mut methods = class.methods(name)?;
    if methods.is_empty() {
        return Err(HookError::NoMethod(name.to_owned()));
    }
    let overloads = describe(hook, &methods, program);
    methods.retain(|method| fits(hook, method, program));
    let several = describe(hook, &methods, program);
    let method = methods.pop().ok_or_else(|| {
        let names: Vec<_> = hook.parameters.iter().map(|one| one.name).collect();
        let mismatch = if hook.after {
            HookError::After
        } else {
            HookError::Before
        };
        mismatch(names.join(", "), overloads)
    })?;
    if !methods.is_empty() {
        return Err(HookError::SeveralMethods(several));
    }
    let result = CsType::new(program, method.class.module, &method.result);
    if let Some(skip) = hook.skip
        && !(skip.matches)(result)
    {
        return Err(HookError::Skip(skip.name, result.describe()));
    }
    let code = method.code(&program.runtime);
    let code = code.map_err(|_| HookError::NoCode)?;
    if hook.after && has_tail_call(code) {
        return Err(HookError::TailCall);
    }
    // Their code returns what is in the task, which is of another type than the declared result.
    if method.is_runtime_async && hook.after {
        return Err(HookError::RuntimeAsync("`after`"));
    }
    if method.is_runtime_async && hook.skip.is_some() {
        return Err(HookError::RuntimeAsync("skipping"));
    }
    // Everything that can be wrong with what the hook makes comes to light here.
    variable(hook, &method, program)?;
    call(hook, &method, program, 0, 0)?;
    Ok(method)
}

/// Returns all arguments and results that a hook can change.
fn changed<'a>(
    hook: &Hook,
    method: &'a Method<'_>,
    program: &'a Program,
) -> Vec<(Source, CsType<'a>)> {
    let types = handed_over(hook, method, program);
    let pairs = hook.parameters.iter().zip(types);
    pairs
        // Only `&mut T` fits without matching.
        .filter(|(parameter, (_, cs_type))| !(parameter.matches)(*cs_type))
        .map(|(_, one)| one)
        .collect()
}

/// Returns what a method hands over to a hook, where the result comes first if there is one.
fn handed_over<'a>(
    hook: &Hook,
    method: &'a Method<'_>,
    program: &'a Program,
) -> Vec<(Source, CsType<'a>)> {
    let cs_type = |signature| CsType::new(program, method.class.module, signature);
    let result = cs_type(&method.result);
    let has_result = hook.after && result.keyword() != Some("void");
    let arguments = method.parameters.iter().map(cs_type);
    has_result
        .then_some((Source::Result, result))
        .into_iter()
        .chain((0..).map(Source::Argument).zip(arguments))
        .collect()
}

fn describe(hook: &Hook, methods: &[Method<'_>], program: &Program) -> String {
    let describe = |method| {
        let types = handed_over(hook, method, program);
        let names: Vec<_> = types.iter().map(|(_, one)| one.describe()).collect();
        names.join(", ")
    };
    let names: Vec<_> = methods.iter().map(describe).collect();
    names.join(") or (")
}

fn fits(hook: &Hook, method: &Method<'_>, program: &Program) -> bool {
    let types = handed_over(hook, method, program);
    let matches = |(rust, (source, cs_type)): (&Parameter, _)| match source {
        Source::Argument(_) if hook.after => (rust.matches)(cs_type),
        _ => (rust.matches_changeable)(cs_type),
    };
    hook.parameters.len() == types.len() && hook.parameters.iter().zip(types).all(matches)
}

/// Returns the call of a hook that fits, whose signature ECMA-335 encodes like that of a static method.
///
/// `result` is the index of the variable for the result of the method, and `variable` that of the hook's own.
fn call(
    hook: &Hook,
    method: &Method<'_>,
    program: &Program,
    result: u16,
    variable: u16,
) -> Result<Call, MakeError> {
    let count = compress_data(hook.parameters.len() as u32 + 1)
        .expect("a function should have fewer parameters than fit into 29 bits");
    let returned = if hook.skip.is_some() {
        CorElementType::ELEMENT_TYPE_I4
    } else {
        CorElementType::ELEMENT_TYPE_VOID
    };
    let mut signature = vec![0];
    signature.extend(count);
    signature.push(returned.0 as u8);
    let mut loads = Vec::new();
    let types = handed_over(hook, method, program);
    for (parameter, (source, cs_type)) in hook.parameters.iter().zip(types) {
        // A `ref` is an address already.
        let is_ref = cs_type.referenced().is_some();
        let needs_address = !is_ref && (cs_type.is_struct() || parameter.raw == ADDRESS);
        signature.extend(if is_ref || needs_address {
            ADDRESS
        } else {
            parameter.raw
        });
        match (source, needs_address) {
            (Source::Argument(index), false) => loads.push(Instruction::ldarg(index)),
            (Source::Argument(index), true) => loads.push(Instruction::ldarga(index)),
            (Source::Result, false) => loads.push(Instruction::ldloc(result)),
            (Source::Result, true) => loads.push(Instruction::ldloca(result)),
        }
    }
    // Last comes the place for a result from the hook, or null.
    signature.push(CorElementType::ELEMENT_TYPE_I.0 as u8);
    let kind = hook.skip.map_or(Kind::Run, |skip| skip.kind);
    loads.push(match kind {
        Kind::Run | Kind::Nothing => Instruction::ldc_i4(0),
        _ => Instruction::ldloca(variable),
    });
    loads.push(Instruction::conv_u());
    let mut checks = Vec::new();
    for (source, cs_type) in changed(hook, method, program) {
        let address = match source {
            Source::Argument(index) => Instruction::ldarga(index),
            Source::Result => Instruction::ldloca(result),
        };
        checks.extend(make::checks(&[address], cs_type, method.class, program)?);
    }
    let made = CsType::new(program, method.class.module, &method.result);
    let address = [Instruction::ldloca(variable)];
    let made = kind.make(&address, made, method.class, program)?;
    let module = method.class.module;
    let signature = module.signature_token(&program.runtime, &signature);
    Ok(Call {
        function: (hook.function)(),
        signature: signature.map_err(metadata::Error::from)?,
        loads,
        checks,
        skip: hook.skip.map(|_| made),
    })
}

/// Checks that strings look as [`Str`](crate::Str) expects, because the runtime has no such promise.
fn check_strings(runtime: &ICorProfilerInfo10) -> Result<(), InstallError> {
    let (mut len, mut text) = (0, 0);
    // SAFETY: There is room for both offsets.
    check("GetStringLayout2", unsafe {
        runtime.GetStringLayout2(&mut len, &mut text)
    })?;
    if (len as usize, text as usize) != (STRING_LEN, STRING_TEXT) {
        return Err(InstallError::Strings);
    }
    Ok(())
}
