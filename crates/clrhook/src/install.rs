//! Puts the hooks of a library into the program.

use std::collections::BTreeMap;

use clr_profiler_il::{Instruction, MethodHeader, Opcode, compress_data};
use clr_profiler_sys::{
    COR_PRF_MONITOR, COR_PRF_REJIT_FLAGS, CorElementType, ICorProfilerInfo10, IUnknown, ModuleID,
    Token, ULONG, mdMethodDef,
};
use thiserror::Error;

use crate::body::{Awaited, Call, Changes, add_calls, branch, has_tail_call};
use crate::hook::{Hook, Parameter};
use crate::layout::Layouts;
use crate::make::{self, Kind, MakeError};
use crate::metadata::{self, ClassError, CsType, Method, Module, Program};
use crate::object::{OBJECT, STRING_LEN, STRING_TEXT};
use crate::passed;
use crate::runtime::{CallError, check, enter, query};
use crate::task::{self, Completion};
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
    #[error(
        "no method with these parameters returns a task with a value, but the methods take ({0})"
    )]
    NoTask(String),
    #[error(
        "several methods with tasks have this name, so add the types of one, as in `:Name(int)`: ({0})"
    )]
    SeveralTasks(String),
    #[error("the value of the task has a `T` in its type, so the method has to be `async` itself")]
    OpenTask,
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
        program.is_checked.set(true);
        let methods = targets
            .into_iter()
            .map(|(id, targets)| Ok((id, HookedMethod::new(&program, &targets)?)))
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
    fn new(program: &Program, targets: &[Target<'_>]) -> Result<Self, InstallError> {
        let target = targets.first().map_or("", |one| one.hook.target);
        let code =
            new_code(program, targets).map_err(|source| InstallError::Body { target, source })?;
        Ok(Self { target, code })
    }
}

/// A hook with the method whose code calls it.
struct Target<'a> {
    hook: &'static Hook,
    method: Method<'a>,
    /// Where the method hands its value over to a task, unless it returns it.
    completion: Option<Completion>,
    /// The method itself, if it only passes on a task whose value the hook changes.
    passes: Option<Method<'a>>,
}

/// Returns the code of a method with the calls of its hooks.
fn new_code(program: &Program, targets: &[Target<'_>]) -> Result<Vec<u8>, MakeError> {
    let Some(Target { method, .. }) = targets.first() else {
        return Ok(Vec::new());
    };
    let module = method.class.module;
    let code = method.code(&program.runtime)?;
    let (passed, others): (Vec<_>, Vec<_>) = targets.iter().partition(|one| one.passes.is_some());
    let passes = passed.first().and_then(|one| one.passes.as_ref());
    let passed: Vec<_> = passed.iter().map(|one| (one.hook, &one.method)).collect();
    let passed = passes.map(|method| passed::wrap(method, &passed, program));
    let (awaited, others): (Vec<_>, Vec<_>) =
        others.into_iter().partition(|one| one.completion.is_some());
    let (after, before): (Vec<_>, Vec<_>) = others.into_iter().partition(|one| one.hook.after);
    let old = MethodHeader::parse(code).map_err(metadata::Error::from)?;
    let old = old.local_var_sig_tok();
    let mut locals = Locals::new(module.locals(old)?.0);
    // The code of a runtime-async method returns what only these hooks expect, and not the declared task.
    let result = after
        .first()
        .and_then(|one| result_type(&one.method, program));
    let result = result.map(|one| locals.add(one));
    let calls = |targets: &[&Target<'_>], result: Option<u16>, locals: &mut Locals| {
        let calls = targets.iter().map(|one| {
            let result = result.unwrap_or_default();
            call(one.hook, &one.method, program, result, locals)
        });
        calls.collect::<Result<Vec<_>, _>>()
    };
    let completion = awaited
        .first()
        .and_then(|one| Some((one, one.completion.as_ref()?)));
    let awaited = match completion {
        Some((target, completion)) => {
            let value = result_type(&target.method, program).unwrap_or_default();
            let value = locals.add(value);
            let by_ref = [CorElementType::ELEMENT_TYPE_BYREF.0 as u8];
            locals.add([&by_ref[..], &completion.builder].concat());
            locals.add(OBJECT.to_vec());
            Some(Awaited {
                calls: calls(&awaited, Some(value), &mut locals)?,
                completion: completion.clone(),
                locals: value,
            })
        }
        None => None,
    };
    let changes = Changes {
        before: calls(&before, result, &mut locals)?,
        after: calls(&after, result, &mut locals)?,
        result,
        passed: passed.transpose()?,
        awaited,
        locals: locals.token(module, old, program)?,
    };
    Ok(add_calls(code, &changes).map_err(metadata::Error::from)?)
}

/// New local variables for a method.
pub(crate) struct Locals {
    /// The index of the first one.
    first: u16,
    /// The types of all.
    added: Vec<Vec<u8>>,
}

impl Locals {
    /// Returns no variables yet, for a method that has this many.
    pub(crate) fn new(first: u16) -> Self {
        let added = Vec::new();
        Self { first, added }
    }

    /// Returns a signature with these variables behind the old ones, unless there are none.
    pub(crate) fn token(
        &self,
        module: &Module,
        old: Token,
        program: &Program,
    ) -> Result<Option<Token>, metadata::Error> {
        if self.added.is_empty() {
            return Ok(None);
        }
        module
            .add_locals(&program.runtime, old, &self.added)
            .map(Some)
    }

    /// Adds one and returns its index.
    pub(crate) fn add(&mut self, signature: Vec<u8>) -> u16 {
        self.added.push(signature);
        self.first + self.added.len() as u16 - 1
    }
}

/// Returns the type of a variable for the result of a method, unless it has none.
pub(crate) fn result_type(method: &Method<'_>, program: &Program) -> Option<Vec<u8>> {
    let result = CsType::new(program, method.class.module, &method.result);
    if result.keyword() == Some("void") {
        return None;
    }
    // The JIT would trust a more precise type and leave out the check of what a hook puts there.
    Some(if result.is_object() {
        OBJECT.to_vec()
    } else {
        method.result_signature.clone()
    })
}

/// Where a method has what it hands over.
#[derive(Clone, Copy)]
enum Source {
    Result,
    Argument(u16),
}

/// The methods to change, each with its hooks.
type Targets<'a> = BTreeMap<(ModuleID, mdMethodDef), Vec<Target<'a>>>;

/// Finds the methods of all hooks, and everything that is wrong with the hooks and their types.
fn find_methods<'a>(
    hooks: &'static [Hook],
    program: &'a Program,
) -> Result<Targets<'a>, InstallError> {
    let mut targets = Targets::new();
    let mut problems = Vec::new();
    let mut layouts = Layouts::new(program);
    for hook in hooks {
        hook.prepare(&mut layouts);
        match find_method(hook, program) {
            Ok(target) => {
                let id = (target.method.class.module.id, target.method.token);
                targets.entry(id).or_default().push(target);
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
fn find_method<'a>(hook: &'static Hook, program: &'a Program) -> Result<Target<'a>, HookError> {
    let (class_name, name) = hook.target.rsplit_once(':').ok_or(HookError::Colon)?;
    // The parameters don't pick the overload of a task's value, so its name can have their types.
    let types = name.strip_suffix(')').and_then(|name| name.split_once('('));
    let (name, types) = match types {
        Some((name, types)) if hook.awaited => (name, Some(types)),
        _ => (name, None),
    };
    let class = program.find(class_name)?;
    let mut methods = class.methods(name)?;
    if methods.is_empty() {
        return Err(HookError::NoMethod(name.to_owned()));
    }
    let (mut completions, mut passes) = (Vec::new(), None);
    if hook.awaited {
        let all: Vec<_> = methods
            .iter()
            .map(|one| one.describe_parameters(program))
            .collect();
        let mut left = Vec::new();
        let mut fitting = Vec::new();
        for (method, parameters) in methods.into_iter().zip(&all) {
            if types.is_some_and(|types| types != parameters) {
                continue;
            }
            match task::find(&method, program)? {
                Some((found, completion)) => {
                    fitting.push((parameters.clone(), found, completion, None));
                }
                None => left.push((method, parameters)),
            }
        }
        // An overload that is `async` itself is often what the others call.
        if fitting.is_empty() {
            for (method, parameters) in left {
                if let Some(value) = passed::find(&method, program) {
                    let user = method.class.module.global();
                    if value.cs_type(program).is_open() {
                        return Err(HookError::OpenTask);
                    }
                    let found = method.of_value(value, user, program)?;
                    fitting.push((parameters.clone(), found, None, Some(method)));
                }
            }
        }
        if fitting.len() > 1 {
            let names: Vec<_> = fitting.into_iter().map(|(names, ..)| names).collect();
            return Err(HookError::SeveralTasks(names.join(") or (")));
        }
        let (_, method, completion, passed) = fitting
            .pop()
            .ok_or_else(|| HookError::NoTask(all.join(") or (")))?;
        methods = vec![method];
        completions = vec![completion];
        passes = passed;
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
    if method.is_runtime_async && hook.skip.is_some_and(|skip| !skip.goes_on()) {
        return Err(HookError::RuntimeAsync("skipping"));
    }
    // Everything that can be wrong with what the hook makes comes to light here.
    let mut locals = Locals::new(0);
    call(hook, &method, program, 0, &mut locals)?;
    if let Some(passes) = &passes {
        passed::wrap(passes, &[(hook, &method)], program)?;
    }
    Ok(Target {
        hook,
        method,
        completion: completions.pop().flatten(),
        passes,
    })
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
        // Apart from slots, only `&mut T` fits without matching.
        .filter(|(parameter, (_, cs_type))| {
            parameter.slot.is_none() && !(parameter.matches)(*cs_type)
        })
        .map(|(_, one)| one)
        .collect()
}

/// Returns what a method hands over to a hook, where the result comes first if there is one.
fn handed_over<'a>(
    hook: &Hook,
    method: &'a Method<'_>,
    program: &'a Program,
) -> Vec<(Source, CsType<'a>)> {
    let sources = [Source::Result]
        .into_iter()
        .chain((0..).map(Source::Argument));
    let all = sources.zip(method.types(program));
    all.filter(|(source, cs_type)| match source {
        Source::Result => hook.after && cs_type.keyword() != Some("void"),
        Source::Argument(_) => true,
    })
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

pub(crate) fn fits(hook: &Hook, method: &Method<'_>, program: &Program) -> bool {
    let types = handed_over(hook, method, program);
    let matches = |(rust, (source, cs_type)): (&Parameter, _)| match source {
        Source::Argument(_) if hook.after => (rust.matches)(cs_type),
        _ => (rust.matches_changeable)(cs_type),
    };
    hook.parameters.len() == types.len() && hook.parameters.iter().zip(types).all(matches)
}

/// Returns the call of a hook that fits, whose signature ECMA-335 encodes like that of a static method.
///
/// `result` is the index of the variable for the result of the method.
pub(crate) fn call(
    hook: &Hook,
    method: &Method<'_>,
    program: &Program,
    result: u16,
    locals: &mut Locals,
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
    let (mut loads, mut checks) = (Vec::new(), Vec::new());
    let types = handed_over(hook, method, program);
    for (parameter, (source, cs_type)) in hook.parameters.iter().zip(types) {
        // The value of a `T` becomes an object, whose class says what it is.
        let value = if cs_type.is_parameter() {
            if method.allows_ref_struct(cs_type)? {
                return Err(MakeError::RefStruct);
            }
            let class = make::token(cs_type, method.class, program)?;
            Some([source.load(result), Instruction::box_(class)])
        } else {
            None
        };
        // A `ref` is an address already.
        let is_ref = cs_type.referenced().is_some();
        let needs_address = !is_ref && (cs_type.is_struct() || parameter.raw == ADDRESS);
        signature.extend(if is_ref || needs_address {
            ADDRESS
        } else {
            parameter.raw
        });
        if let Some(kind) = parameter.slot {
            let slot = Slot {
                place: locals.add(make::slot(method.class, program)?),
                new: locals.add(kind.variable(cs_type, method.class, program)?.signature),
            };
            let mut old = source.address(result);
            if let Some(value) = value {
                let boxed = locals.add(OBJECT.to_vec());
                loads.extend(value);
                loads.push(Instruction::stloc(boxed));
                old = Instruction::ldloca(boxed);
            }
            loads.extend(slot.fill(old));
            let made = [Instruction::ldloca(slot.new)];
            let made = kind.make(&made, cs_type, method.class, program)?;
            checks.extend(slot.take(made, source.store(result)));
        } else if let Some(value) = value {
            loads.extend(value);
        } else if needs_address {
            loads.push(source.address(result));
        } else {
            loads.push(source.load(result));
        }
    }
    // Last comes the place for a result from the hook, or null.
    signature.push(CorElementType::ELEMENT_TYPE_I.0 as u8);
    let kind = hook.skip.map_or(Kind::Run, |skip| skip.kind);
    let made = CsType::new(program, method.class.module, &method.result);
    let made = if matches!(kind, Kind::Run | Kind::Nothing) {
        loads.push(Instruction::ldc_i4(0));
        Vec::new()
    } else {
        if !matches!(kind, Kind::Then(_)) && method.allows_ref_struct(made)? {
            return Err(MakeError::RefStruct);
        }
        let variable = locals.add(kind.variable(made, method.class, program)?.signature);
        let address = Instruction::ldloca(variable);
        loads.push(address.clone());
        kind.make(&[address], made, method.class, program)?
    };
    loads.push(Instruction::conv_u());
    for (source, cs_type) in changed(hook, method, program) {
        let address = [source.address(result)];
        checks.extend(make::checks(&address, cs_type, method.class, program)?);
    }
    let module = method.class.module;
    let signature = module.signature_token(&program.runtime, &signature);
    Ok(Call {
        function: (hook.function)(),
        signature: signature.map_err(metadata::Error::from)?,
        loads,
        checks,
        skip: hook.skip.map(|_| made),
        goes_on: hook.skip.is_some_and(|skip| skip.goes_on()),
    })
}

impl Source {
    /// Returns what puts the value on the stack, where `result` is the variable for the result.
    fn load(self, result: u16) -> Instruction {
        match self {
            Self::Argument(index) => Instruction::ldarg(index),
            Self::Result => Instruction::ldloc(result),
        }
    }

    /// Returns what puts the address of the value on the stack.
    fn address(self, result: u16) -> Instruction {
        match self {
            Self::Argument(index) => Instruction::ldarga(index),
            Self::Result => Instruction::ldloca(result),
        }
    }

    /// Returns what replaces the value with that on the stack.
    fn store(self, result: u16) -> Instruction {
        match self {
            Self::Argument(index) => Instruction::starg(index),
            Self::Result => Instruction::stloc(result),
        }
    }
}

/// The local variables behind a `Slot`.
struct Slot {
    /// The one that the hook gets, with the addresses of the old value and of the other variable.
    place: u16,
    /// The one for what the method needs to make the new value.
    new: u16,
}

impl Slot {
    /// Returns what fills the first variable and puts its address on the stack.
    fn fill(&self, old: Instruction) -> Vec<Instruction> {
        let place = Instruction::ldloca(self.place);
        let mut code = vec![place.clone(), old];
        code.extend([Instruction::conv_u(), Instruction::stind_i()]);
        code.extend(self.new_place());
        code.push(Instruction::ldloca(self.new));
        code.extend([Instruction::conv_u(), Instruction::stind_i(), place]);
        code
    }

    /// Returns what replaces the old value with what `made` puts on the stack, if the hook has set one.
    fn take(&self, made: Vec<Instruction>, store: Instruction) -> Vec<Instruction> {
        let mut code = self.new_place().to_vec();
        code.push(Instruction::ldind_i());
        code.push(branch(Opcode::BRTRUE, made.len() as i32 + 2));
        code.extend(made);
        code.push(store);
        code
    }

    /// Returns what puts the place for the address of the second variable on the stack.
    fn new_place(&self) -> [Instruction; 3] {
        [
            Instruction::ldloca(self.place),
            Instruction::ldc_i4(size_of::<usize>() as i32),
            Instruction::add(),
        ]
    }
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
