//! Finding the code that puts the value into the task of an `async` method.

use clr_profiler_il::{Instruction, Opcode, Operand, Signature, TypeSignature};
use clr_profiler_sys::Token;

use crate::metadata::{Argument, Error, Method, Program};

/// The attribute by which the compiler names the class with the code of an `async` method.
const STATE_MACHINE: &str = "System.Runtime.CompilerServices.AsyncStateMachineAttribute";
/// The field of that class with what makes the task.
const BUILDER: &str = "<>t__builder";

/// Code that hands a value over to a task.
#[derive(Clone, Debug)]
pub(crate) struct Completion {
    /// The type of what makes the task, as in a signature.
    pub(crate) builder: Vec<u8>,
    /// The positions of all instructions that call its `SetResult`, with it and the value on the stack.
    pub(crate) sites: Vec<usize>,
    /// The token of its `SetException`.
    pub(crate) set_exception: Token,
}

/// Returns the method whose code has the value for the task of another one, unless that is no `async` method with one.
///
/// It takes nothing and has the value as its result.
/// Without a [`Completion`], its code also returns the value.
pub(crate) fn find<'a>(
    method: &Method<'a>,
    program: &'a Program,
) -> Result<Option<(Method<'a>, Option<Completion>)>, Error> {
    if method.is_runtime_async {
        let TypeSignature::GenericInstance { arguments, .. } = &method.result else {
            return Ok(None);
        };
        let [value] = &arguments[..] else {
            return Ok(None);
        };
        let argument = Argument::new(method.class.module, value.clone());
        return Ok(Some((
            method.of_value(argument, method.class, program)?,
            None,
        )));
    }
    let module = method.class.module;
    let Some(name) = module.attribute_text(method.token, STATE_MACHINE) else {
        return Ok(None);
    };
    let Some(class) = module.find(&name) else {
        return Ok(None);
    };
    let (Some(move_next), Some(builder)) =
        (class.methods("MoveNext")?.pop(), class.field_type(BUILDER))
    else {
        return Ok(None);
    };
    let TypeSignature::GenericInstance { arguments, .. } = &builder else {
        return Ok(None);
    };
    let body = clr_profiler_il::Method::parse(move_next.code(&program.runtime)?)?;
    let mut set_exception = None;
    let (mut sites, mut value, mut bytes) = (Vec::new(), None, None);
    for (index, instruction) in body.instructions.iter().enumerate() {
        let Some(member) = called(instruction).and_then(|token| module.member(token)) else {
            continue;
        };
        // The code of the method can call methods with these names on other objects.
        if member.class_type.as_ref() != Some(&builder) {
            continue;
        }
        match &*member.name {
            "SetResult" => {
                let Signature::Method(signature) = Signature::parse(member.signature)? else {
                    return Ok(None);
                };
                value = signature.parameters.into_iter().next();
                bytes = Some(member.class_signature.to_vec());
                sites.push(index);
            }
            "SetException" => set_exception = called(instruction),
            _ => {}
        }
    }
    let (Some(value), Some(builder), Some(set_exception)) = (value, bytes, set_exception) else {
        return Ok(None);
    };
    let value = match value {
        TypeSignature::GenericParameter { index, .. } => arguments.get(index as usize).cloned(),
        other => Some(other),
    };
    let Some(value) = value else {
        return Ok(None);
    };
    let completion = Completion {
        builder,
        sites,
        set_exception,
    };
    let method = move_next.of_value(Argument::new(module, value), move_next.class, program)?;
    Ok(Some((method, Some(completion))))
}

/// Returns the token of the method that an instruction calls.
fn called(instruction: &Instruction) -> Option<Token> {
    match instruction.operand {
        Operand::InlineMethod(token) if instruction.opcode == Opcode::CALL => Some(token),
        _ => None,
    }
}
