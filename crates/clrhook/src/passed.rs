//! Changing the values of tasks that a method gets from elsewhere and only passes on.
//!
//! The value isn't there yet when such a method returns, so it returns a task that waits for the first one.

use clr_profiler_il::{Instruction, Method as Body, Opcode, Operand, TypeSignature};
use clr_profiler_sys::Token;

use crate::body::{Changes, add_calls};
use crate::hook::Hook;
use crate::install::{Locals, call, result_type};
use crate::make::MakeError;
use crate::metadata::{Argument, CsType, Error, Method, Program};

const TASK: &str = "System.Private.CoreLib!System.Threading.Tasks.Task";
const TASK_WITH_VALUE: &str = "System.Private.CoreLib!System.Threading.Tasks.Task`1";
const VALUE_TASK: &str = "System.Private.CoreLib!System.Threading.Tasks.ValueTask`1";
const FUNCTION: &str = "System.Private.CoreLib!System.Func`2";
const CANCELLATION: &str = "System.Private.CoreLib!System.Threading.CancellationToken";
const SCHEDULER: &str = "System.Private.CoreLib!System.Threading.Tasks.TaskScheduler";
const EXTENSIONS: &str = "System.Private.CoreLib!System.Threading.Tasks.TaskExtensions";
/// `TaskContinuationOptions.ExecuteSynchronously`, with which a task that has its value already stays like that.
const EXECUTE_SYNCHRONOUSLY: i32 = 0x80000;

/// Returns the type of the value in the task that a method returns, unless there is none.
pub(crate) fn find<'a>(method: &Method<'a>, program: &'a Program) -> Option<Argument<'a>> {
    let module = method.class.module;
    let TypeSignature::GenericInstance { arguments, .. } = &method.result else {
        return None;
    };
    let task = CsType::new(program, module, &method.result)
        .instance()
        .ok()?;
    let is_task = [TASK_WITH_VALUE, VALUE_TASK]
        .iter()
        .any(|name| program.find(name).is_ok_and(|class| class == task.class));
    let value = arguments.first().filter(|_| is_task)?;
    Some(Argument::new(module, value.clone()))
}

/// Returns a static method that takes the task and returns the one with the changed value.
///
/// Each hook comes with a method that returns the value itself.
pub(crate) fn wrap(
    method: &Method<'_>,
    hooks: &[(&'static Hook, &Method<'_>)],
    program: &Program,
) -> Result<Token, MakeError> {
    let module = method.class.module;
    let user = module.global();
    let value = find(method, program).ok_or(Error::Classes)?;
    let value_type = value.cs_type(program).encode(user)?;
    let task = program.generic(TASK_WITH_VALUE, vec![value.clone()])?;
    let task_type = task.cs_type(program).encode(user)?;
    let returned = CsType::new(program, module, &method.result);
    let returned_type = returned.encode(user)?;
    // Finds a method by a part of its parameters, and returns its token with the types that it needs.
    let token = |made: &Argument<'_>, name: &str, parameters: &str, types: &[&[u8]]| {
        let made = made.cs_type(program);
        let methods = made.instance()?.class.methods(name)?;
        let mut methods = methods.into_iter();
        let method = methods.find(|one| one.describe_parameters(program).contains(parameters));
        let method = method.ok_or(Error::Classes)?;
        method.token_with(made, user, program, types)
    };
    let add = |part: usize, parameter: &[u8], result: &[u8], code: &[u8]| {
        let signature = [&[0, 1], result, parameter].concat();
        let key = (method.token as usize, part);
        program.add_method(module, key, &signature, code)
    };
    let body = |code: Vec<Instruction>| Ok::<_, Error>(Body::tiny(code)?.to_bytes());

    let mut locals = Locals::new(0);
    let mut calls = Vec::new();
    let result = hooks
        .first()
        .and_then(|(_, value)| result_type(value, program));
    let result = locals.add(result.ok_or(Error::Classes)?);
    for (hook, value) in hooks {
        calls.push(call(hook, value, program, result, &mut locals)?);
    }
    let changes = Changes {
        after: calls,
        result: Some(result),
        locals: locals.token(module, Token::from_raw(0), program)?,
        ..Changes::default()
    };
    let code = body(vec![
        Instruction::ldarg(0),
        Instruction::callvirt(token(&task, "get_Result", "", &[])?),
        Instruction::ret(),
    ])?;
    let code = add_calls(&code, &changes).map_err(Error::from)?;
    let change = add(1, &task_type, &value_type, &code)?;

    // A task that has failed or was cancelled goes on as it is.
    let plain = program.find_argument(TASK)?;
    let same = [Instruction::ldarg(0), Instruction::ret()];
    let mut code = vec![
        Instruction::ldarg(0),
        Instruction::callvirt(token(&plain, "get_IsCompletedSuccessfully", "", &[])?),
        jump_over(&same),
    ];
    code.extend(same.clone());
    code.extend([
        Instruction::ldarg(0),
        Instruction::call(change),
        Instruction::call(token(&plain, "FromResult", "", &[&value_type])?),
        Instruction::ret(),
    ]);
    let finish = add(2, &task_type, &task_type, &body(code)?)?;

    let continuation = program.generic(FUNCTION, vec![task.clone(), task.clone()])?;
    let cancellation = program.find_argument(CANCELLATION)?;
    let scheduler = program.find_argument(SCHEDULER)?;
    let extensions = program.find_argument(EXTENSIONS)?;
    let follow = [
        Instruction::ldnull(),
        Instruction::ldftn(finish),
        Instruction::newobj(token(&continuation, ".ctor", "", &[])?),
        Instruction::call(token(&cancellation, "get_None", "", &[])?),
        Instruction::ldc_i4(EXECUTE_SYNCHRONOUSLY),
        Instruction::call(token(&scheduler, "get_Default", "", &[])?),
        Instruction::callvirt(token(
            &task,
            "ContinueWith",
            ", T>, System.Threading.CancellationToken, ",
            &[&task_type],
        )?),
        Instruction::call(token(&extensions, "Unwrap", "`1<T>", &[&value_type])?),
    ];
    let mut code;
    // The bytes of the types can differ for the same class, because a module can refer to it in several ways.
    if !returned.is_struct() {
        code = vec![Instruction::ldarg(0), jump_over(&same)];
        code.extend(same);
        code.push(Instruction::ldarg(0));
        code.extend(follow);
    } else {
        let returned = program.generic(VALUE_TASK, vec![value.clone()])?;
        code = vec![
            Instruction::ldarga(0),
            Instruction::call(token(&returned, "AsTask", "", &[])?),
        ];
        code.extend(follow);
        code.push(Instruction::newobj(token(
            &returned,
            ".ctor",
            ".Task`1<T>",
            &[],
        )?));
    }
    code.push(Instruction::ret());
    Ok(add(3, &returned_type, &returned_type, &body(code)?)?)
}

/// Returns a branch over some code if the value on the stack isn't null or false.
fn jump_over(code: &[Instruction]) -> Instruction {
    let distance: usize = code.iter().map(Instruction::len).sum();
    Instruction {
        opcode: Opcode::BRTRUE,
        operand: Operand::InlineBrTarget(distance as i32),
    }
}
