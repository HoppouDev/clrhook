//! Adds calls of hooks to the body of a method.

use std::collections::HashMap;

use clr_profiler_il::{
    CorExceptionFlag, Error, ErrorKind, FatSectionClause, FatSectionHeader, Instruction, Label,
    Method, MethodEditor, Opcode, Operand, Section,
};
use clr_profiler_sys::Token;

use crate::task::Completion;

/// The flag in the first byte of a large header that makes local variables start as zero.
const ZEROED: u8 = 0x10;

/// How many bytes a handler takes behind the code.
const CLAUSE_LENGTH: usize = 24;

/// A call of a hook.
#[derive(Clone, Debug)]
pub(crate) struct Call {
    pub(crate) function: *const (),
    pub(crate) signature: Token,
    /// What puts the arguments of the function on the stack.
    pub(crate) loads: Vec<Instruction>,
    /// What checks and makes the arguments that the function has changed.
    ///
    /// In all code from here on, a branch counts the instructions up to its target, as `branch` returns it.
    pub(crate) checks: Vec<Instruction>,
    /// What puts the result of the hook on the stack, if it can make the method return at once.
    pub(crate) skip: Option<Vec<Instruction>>,
    /// Whether that puts nothing there, and the method goes on behind it.
    pub(crate) goes_on: bool,
}

/// What changes in the body of a method.
#[derive(Clone, Debug, Default)]
pub(crate) struct Changes {
    /// The signature of all local variables, if there are new ones.
    pub(crate) locals: Option<Token>,
    /// The calls at the start of the method.
    pub(crate) before: Vec<Call>,
    /// The calls where the method returns.
    pub(crate) after: Vec<Call>,
    /// The variable for the result meanwhile, unless there is none.
    pub(crate) result: Option<u16>,
    /// The method that takes the task which this one would return, and returns another.
    pub(crate) passed: Option<Token>,
    /// The calls before the method hands a value over to a task.
    pub(crate) awaited: Option<Awaited>,
}

/// Calls that see the value of a task.
#[derive(Clone, Debug)]
pub(crate) struct Awaited {
    pub(crate) calls: Vec<Call>,
    /// Where the method does it.
    pub(crate) completion: Completion,
    /// The first of three variables: for the value, for the address of what makes the task, and for an exception.
    pub(crate) locals: u16,
}

/// The labels of the code around the calls for a task.
struct Guard {
    start: Label,
    handler: Label,
    end: Label,
}

/// Returns the body of a method with calls added.
pub(crate) fn add_calls(body: &[u8], changes: &Changes) -> Result<Vec<u8>, Error> {
    let mut editor = MethodEditor::parse(body)?;
    if let Some(locals) = changes.locals {
        // A small header has no such flag, but also no variables that could need it.
        editor.set_local_signature(locals, body[0] & ZEROED != 0);
    }
    let instructions = Method::parse(body)?.instructions;
    let old: Vec<_> = editor.labels().collect();
    let passed = changes.passed.map(Instruction::call);
    let returns = || {
        let pairs = old.iter().zip(&instructions);
        pairs.filter(|(_, one)| one.opcode == Opcode::RET)
    };
    if !changes.after.is_empty() {
        let result = changes.result;
        let store = result.map_or_else(Instruction::nop, Instruction::stloc);
        let load = result.map(Instruction::ldloc);
        let end = load.into_iter().chain(passed).chain([Instruction::ret()]);
        for (label, _) in returns() {
            // Jumps to the old `ret` lead to what replaces it.
            editor.replace(*label, store.clone())?;
            editor.insert_after(*label, end.clone())?;
            insert(&mut editor, &changes.after, Some(*label), None)?;
        }
    } else if let Some(passed) = passed {
        for (label, _) in returns() {
            editor.replace(*label, passed.clone())?;
            editor.insert_after(*label, [Instruction::ret()])?;
        }
    }
    let mut guards = Vec::new();
    if let Some(awaited) = &changes.awaited {
        for site in &awaited.completion.sites {
            let label = *old.get(*site).ok_or(ErrorKind::InvalidCil)?;
            guards.push(guard(&mut editor, label, &instructions[*site], awaited)?);
        }
    }
    insert(&mut editor, &changes.before, None, None)?;
    let awaited = changes.awaited.iter().flat_map(|one| &one.calls);
    let calls: Vec<_> = changes
        .before
        .iter()
        .chain(&changes.after)
        .chain(awaited)
        .collect();
    // The function is on the stack with its arguments.
    let codes = calls
        .iter()
        .flat_map(|call| [&call.loads, &call.checks].into_iter().chain(&call.skip));
    // No instruction in there puts more than one value on the stack.
    let needed = (codes.map(Vec::len).max().unwrap_or(0) + 1) as u16;
    editor.set_max_stack(editor.max_stack().max(needed));
    let new = editor.emit()?;
    match &changes.awaited {
        Some(awaited) => add_handlers(&new, &editor, &guards, awaited.completion.set_exception),
        None => Ok(new),
    }
}

/// Inserts the calls for a task in place of an instruction that hands the value over, which follows them.
///
/// The method no longer catches exceptions there, so what comes from a check or a constructor needs a handler.
fn guard(
    editor: &mut MethodEditor,
    label: Label,
    set_result: &Instruction,
    awaited: &Awaited,
) -> Result<Guard, Error> {
    let [value, builder, exception] = [0, 1, 2].map(|index| awaited.locals + index);
    editor.replace(label, Instruction::stloc(value))?;
    let code = [
        Instruction::stloc(builder),
        Instruction::nop(),
        Instruction::stloc(exception),
        Instruction::ldloc(builder),
        Instruction::ldloc(exception),
        Instruction::call(awaited.completion.set_exception),
        Instruction::ldloc(builder),
        Instruction::ldloc(value),
        set_result.clone(),
    ];
    editor.insert_after(label, code)?;
    let labels: Vec<_> = editor.labels().skip_while(|one| *one != label).collect();
    let [_, _, start, handler, _, _, _, end, _, _, next, ..] = labels[..] else {
        return Err(ErrorKind::InvalidCil.into());
    };
    editor.insert_branch_before(handler, Opcode::LEAVE, end)?;
    editor.insert_branch_before(end, Opcode::LEAVE, next)?;
    insert(editor, &awaited.calls, Some(start), Some((end, value)))?;
    Ok(Guard {
        start,
        handler,
        end,
    })
}

/// Adds a handler for each guard to a finished body, because the editor has no way to do that.
fn add_handlers(
    body: &[u8],
    editor: &MethodEditor,
    guards: &[Guard],
    set_exception: Token,
) -> Result<Vec<u8>, Error> {
    let mut method = Method::parse(body)?;
    let mut offsets = HashMap::new();
    let mut next = 0;
    let mut caught = Vec::new();
    for (label, instruction) in editor.labels().zip(&method.instructions) {
        offsets.insert(label, next);
        if instruction.operand == Operand::InlineMethod(set_exception) {
            caught.push(next);
        }
        next += instruction.len() as u32;
    }
    let Some(Section::FatSection(header, clauses)) = method.sections.first_mut() else {
        return Err(ErrorKind::InvalidSectionHeader.into());
    };
    // The handler of the compiler already names the class of all exceptions.
    let own = clauses.iter().find(|clause| {
        let handler = clause.handler_offset..clause.handler_offset + clause.handler_length;
        clause.flag == CorExceptionFlag::COR_ILEXCEPTION_CLAUSE_NONE
            && caught.iter().any(|offset| handler.contains(offset))
    });
    let class = own.ok_or(ErrorKind::InvalidSectionHeader)?;
    let class = class.class_token_or_filter_offset;
    for guard in guards {
        let [start, handler, end] =
            [guard.start, guard.handler, guard.end].map(|one| offsets[&one]);
        // The runtime takes the first handler that fits, so inner ones come first.
        clauses.insert(
            0,
            FatSectionClause {
                flag: CorExceptionFlag::COR_ILEXCEPTION_CLAUSE_NONE,
                try_offset: start,
                try_length: handler - start,
                handler_offset: handler,
                handler_length: end - handler,
                class_token_or_filter_offset: class,
            },
        );
    }
    header.data_size = (FatSectionHeader::LENGTH + CLAUSE_LENGTH * clauses.len()) as u32;
    Ok(method.to_bytes())
}

/// Inserts calls behind an instruction, or at the start of the method.
///
/// A hook that replaces the result makes the method return it, or go on at `end` with the result in a variable.
fn insert(
    editor: &mut MethodEditor,
    calls: &[Call],
    behind: Option<Label>,
    end: Option<(Label, u16)>,
) -> Result<(), Error> {
    // The last call goes in first, so that each one can jump to what follows it.
    for call in calls.iter().rev() {
        // Jumps back to the first instruction still lead there, so they don't repeat the calls.
        let mut labels = editor.labels();
        if let Some(behind) = behind {
            labels.find(|label| *label == behind);
        }
        let next = labels.next().ok_or(ErrorKind::InvalidCil)?;
        drop(labels);
        insert_code(editor, next, &call.instructions())?;
        if let Some(load) = &call.skip {
            // `Flow::Run` is 0.
            editor.insert_branch_before(next, Opcode::BRFALSE, next)?;
            insert_code(editor, next, load)?;
            if call.goes_on {
                continue;
            }
            if let Some((end, result)) = end {
                editor.insert_before(next, [Instruction::stloc(result)])?;
                editor.insert_branch_before(next, Opcode::LEAVE, end)?;
            } else {
                editor.insert_before(next, [Instruction::ret()])?;
            }
        }
    }
    Ok(())
}

/// Returns a branch for [`insert_code`] to the instruction that is so far away, where 1 is the next one.
pub(crate) fn branch(opcode: Opcode, distance: i32) -> Instruction {
    Instruction {
        opcode,
        operand: Operand::InlineBrTarget(distance),
    }
}

/// Inserts code in which each branch counts the instructions up to its target.
fn insert_code(editor: &mut MethodEditor, next: Label, code: &[Instruction]) -> Result<(), Error> {
    let is_branch = |one: &Instruction| matches!(one.operand, Operand::InlineBrTarget(_));
    if !code.iter().any(is_branch) {
        return editor.insert_before(next, code.iter().cloned());
    }
    // The editor needs the target first, so a `nop` takes the place of a branch until all are there.
    let others = code.iter().map(|one| {
        if is_branch(one) {
            Instruction::nop()
        } else {
            one.clone()
        }
    });
    // More code can follow later, so the last target gets an instruction of its own.
    editor.insert_before(next, others.chain([Instruction::nop()]))?;
    let labels: Vec<_> = editor.labels().take_while(|one| *one != next).collect();
    let labels = &labels[labels.len() - code.len() - 1..];
    for (index, one) in code.iter().enumerate() {
        if let Operand::InlineBrTarget(distance) = one.operand {
            let target = index.checked_add_signed(distance as isize);
            let target = target.and_then(|target| labels.get(target));
            // The `nop` stays in front, because other branches can lead to it.
            editor.insert_branch_before(
                labels[index + 1],
                one.opcode,
                *target.ok_or(ErrorKind::InvalidCil)?,
            )?;
        }
    }
    Ok(())
}

/// Returns whether a method can end by handing over to another one, which leaves no place for a call after it.
pub(crate) fn has_tail_call(body: &[u8]) -> bool {
    let is_tail_call = |one: &Instruction| [Opcode::TAILCALL, Opcode::JMP].contains(&one.opcode);
    Method::parse(body).is_ok_and(|method| method.instructions.iter().any(is_tail_call))
}

impl Call {
    fn instructions(&self) -> Vec<Instruction> {
        let mut instructions = self.loads.clone();
        instructions.extend([
            Instruction::ldc_i8(self.function as i64),
            Instruction::conv_i(),
            Instruction::calli(self.signature),
        ]);
        instructions.extend(self.checks.iter().cloned());
        instructions
    }
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use super::*;

    fn call(loads: &[Instruction]) -> Call {
        Call {
            function: ptr::without_provenance(0x1234),
            signature: Token::from_raw(0x1100_0001),
            loads: loads.to_vec(),
            checks: Vec::new(),
            skip: None,
            goes_on: false,
        }
    }

    fn before(before: Vec<Call>) -> Changes {
        Changes {
            before,
            ..Changes::default()
        }
    }

    fn opcodes(body: &[u8]) -> Vec<Opcode> {
        let method = Method::parse(body).unwrap();
        method.instructions.iter().map(|one| one.opcode).collect()
    }

    #[test]
    fn calls_in_order_before_the_first_instruction() {
        // A header for one byte of code, and `ret`.
        let loads = [Instruction::ldarg(0), Instruction::ldarga(1)];
        let body = add_calls(&[0x06, 0x2a], &before(vec![call(&[]), call(&loads)])).unwrap();
        let expected = [
            Opcode::LDC_I8,
            Opcode::CONV_I,
            Opcode::CALLI,
            Opcode::LDARG,
            Opcode::LDARGA,
            Opcode::LDC_I8,
            Opcode::CONV_I,
            Opcode::CALLI,
            Opcode::RET,
        ];
        assert_eq!(opcodes(&body), expected);
    }

    #[test]
    fn returns_unless_a_hook_says_to_go_on() {
        let skip = Call {
            skip: Some(Vec::new()),
            ..call(&[])
        };
        let body = add_calls(&[0x06, 0x2a], &before(vec![skip, call(&[])])).unwrap();
        let expected = [
            Opcode::LDC_I8,
            Opcode::CONV_I,
            Opcode::CALLI,
            Opcode::BRFALSE,
            Opcode::RET,
            Opcode::LDC_I8,
            Opcode::CONV_I,
            Opcode::CALLI,
            Opcode::RET,
        ];
        assert_eq!(opcodes(&body), expected);
        // The jump leads past the one byte of the first `ret`.
        let method = Method::parse(&body).unwrap();
        assert_eq!(
            format!("{:?}", method.instructions[3].operand),
            "InlineBrTarget(1)"
        );
    }

    #[test]
    fn counts_the_instructions_up_to_the_target_of_a_branch() {
        let checks = vec![
            Instruction::ldc_i4(1),
            branch(Opcode::BRTRUE, 2),
            branch(Opcode::BR, 3),
            Instruction::ldc_i4(2),
            branch(Opcode::BRFALSE, -4),
        ];
        let call = Call {
            checks,
            skip: Some(vec![Instruction::ldc_i4(3)]),
            ..call(&[])
        };
        let body = add_calls(&[0x06, 0x2a], &before(vec![call])).unwrap();
        let method = Method::parse(&body).unwrap();
        let mut ends = Vec::new();
        for one in &method.instructions {
            ends.push(ends.last().unwrap_or(&0) + one.len() as i32);
        }
        // Each jump as the instruction before its target.
        let jumps = method
            .instructions
            .iter()
            .zip(&ends)
            .filter_map(|(one, end)| {
                let Operand::InlineBrTarget(distance) = one.operand else {
                    return None;
                };
                let before = ends.iter().position(|one| *one == end + distance);
                Some((one.opcode, method.instructions[before.unwrap()].opcode))
            });
        let expected = [
            (Opcode::BRTRUE, Opcode::BR),
            (Opcode::BR, Opcode::BRFALSE),
            (Opcode::BRFALSE, Opcode::CALLI),
            // This is that of the hook, which leads past its `ret`.
            (Opcode::BRFALSE, Opcode::RET),
        ];
        assert_eq!(jumps.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn makes_room_for_every_argument() {
        let loads = vec![Instruction::ldarg(0); 20];
        let changes = Changes {
            after: vec![call(&loads)],
            ..Changes::default()
        };
        let body = add_calls(&[0x06, 0x2a], &changes).unwrap();
        assert_eq!(Method::parse(&body).unwrap().header.max_stack(), 21);
    }

    #[test]
    fn keeps_a_loop_to_the_start_out_of_the_call() {
        // A header for five bytes of code, and `ldarg.0`, `brtrue.s` to the start, `nop` and `ret`.
        let body = [0x16, 0x02, 0x2d, 0xfd, 0x00, 0x2a];
        let body = add_calls(&body, &before(vec![call(&[Instruction::ldarg(0)])])).unwrap();
        let method = Method::parse(&body).unwrap();
        let loop_end = method
            .instructions
            .iter()
            .rposition(|one| one.opcode == Opcode::BRTRUE_S);
        assert_eq!(
            format!("{:?}", method.instructions[loop_end.unwrap()].operand),
            "ShortInlineBrTarget(-3)"
        );
    }

    #[test]
    fn calls_before_every_return_but_not_when_a_hook_skips_the_method() {
        // A header for five bytes of code, and `ldarg.0`, `brfalse.s` to the last `ret`, `ret` and `ret`.
        let body = [0x16, 0x02, 0x2c, 0x01, 0x2a, 0x2a];
        let skip = Call {
            skip: Some(vec![Instruction::ldloc(0)]),
            ..call(&[])
        };
        let changes = Changes {
            locals: Some(Token::from_raw(0x1100_0002)),
            after: vec![call(&[Instruction::ldloca(0)])],
            result: Some(0),
            ..before(vec![skip])
        };
        let body = add_calls(&body, &changes).unwrap();
        let before = [
            Opcode::LDC_I8,
            Opcode::CONV_I,
            Opcode::CALLI,
            Opcode::BRFALSE,
            Opcode::LDLOC,
            Opcode::RET,
        ];
        let after = [
            Opcode::STLOC,
            Opcode::LDLOCA,
            Opcode::LDC_I8,
            Opcode::CONV_I,
            Opcode::CALLI,
            Opcode::LDLOC,
            Opcode::RET,
        ];
        let own = [Opcode::LDARG_0, Opcode::BRFALSE_S];
        assert_eq!(opcodes(&body), [&before[..], &own, &after, &after].concat());
        // The jump leads past the first of both, which has 28 bytes.
        let method = Method::parse(&body).unwrap();
        assert_eq!(
            format!("{:?}", method.instructions[7].operand),
            "ShortInlineBrTarget(28)"
        );
    }

    #[test]
    fn returns_early_when_a_hook_replaces_the_result() {
        let replace = Call {
            skip: Some(vec![Instruction::ldnull()]),
            ..call(&[])
        };
        let changes = Changes {
            locals: Some(Token::from_raw(0x1100_0002)),
            after: vec![replace, call(&[])],
            result: Some(0),
            ..Changes::default()
        };
        let body = add_calls(&[0x06, 0x2a], &changes).unwrap();
        let expected = [
            Opcode::STLOC,
            Opcode::LDC_I8,
            Opcode::CONV_I,
            Opcode::CALLI,
            Opcode::BRFALSE,
            Opcode::LDNULL,
            Opcode::RET,
            Opcode::LDC_I8,
            Opcode::CONV_I,
            Opcode::CALLI,
            Opcode::LDLOC,
            Opcode::RET,
        ];
        assert_eq!(opcodes(&body), expected);
    }

    #[test]
    fn catches_what_happens_between_a_value_and_its_task() {
        let (set_result, set_exception) = (0x0a00_0001, 0x0a00_0002);
        let exception = 0x0100_0003;
        let mut code = vec![0x00, 0xde, 0x0b];
        // The compiler's handler: `stloc.0`, `ldarg.0`, `ldloc.0`, `call` and `leave.s` to `ret`.
        code.extend([0x0a, 0x02, 0x06, 0x28]);
        code.extend(u32::to_le_bytes(set_exception));
        code.extend([0xde, 0x08, 0x00]);
        // Then `ldarg.0`, `ldloc.1`, `call` and `ret`.
        code.extend([0x02, 0x07, 0x28]);
        code.extend(u32::to_le_bytes(set_result));
        code.push(0x2a);
        let clause = FatSectionClause {
            flag: CorExceptionFlag::COR_ILEXCEPTION_CLAUSE_NONE,
            try_offset: 0,
            try_length: 3,
            handler_offset: 3,
            handler_length: 10,
            class_token_or_filter_offset: exception,
        };
        let mut body = vec![0x1b, 0x30, 8, 0];
        body.extend(u32::to_le_bytes(code.len() as u32));
        body.extend(u32::to_le_bytes(0x1100_0001));
        body.extend(&code);
        body.resize(body.len().next_multiple_of(4), 0);
        body.extend([0x41, 28, 0, 0]);
        body.extend(clause.to_bytes());
        let site = Method::parse(&body).unwrap().instructions.len() - 2;
        let replace = Call {
            skip: Some(vec![Instruction::ldnull()]),
            ..call(&[])
        };
        let changes = Changes {
            locals: Some(Token::from_raw(0x1100_0002)),
            awaited: Some(Awaited {
                calls: vec![replace],
                completion: Completion {
                    builder: Vec::new(),
                    sites: vec![site],
                    set_exception: Token::from_raw(set_exception),
                },
                locals: 5,
            }),
            ..Changes::default()
        };
        let body = add_calls(&body, &changes).unwrap();
        let expected = [
            Opcode::STLOC,
            Opcode::STLOC,
            Opcode::NOP,
            Opcode::LDC_I8,
            Opcode::CONV_I,
            Opcode::CALLI,
            Opcode::BRFALSE,
            Opcode::LDNULL,
            Opcode::STLOC,
            Opcode::LEAVE,
            Opcode::LEAVE,
            Opcode::STLOC,
            Opcode::LDLOC,
            Opcode::LDLOC,
            Opcode::CALL,
            Opcode::LEAVE,
            Opcode::LDLOC,
            Opcode::LDLOC,
            Opcode::CALL,
            Opcode::RET,
        ];
        assert_eq!(&opcodes(&body)[site..], expected);
        let method = Method::parse(&body).unwrap();
        let [Section::FatSection(_, clauses)] = &method.sections[..] else {
            panic!("there should be one section");
        };
        assert_eq!(clauses[1], clause);
        let offset = |index: usize| -> u32 {
            let before = &method.instructions[..site + index];
            before.iter().map(|one| one.len() as u32).sum()
        };
        let own = FatSectionClause {
            try_offset: offset(2),
            try_length: offset(11) - offset(2),
            handler_offset: offset(11),
            handler_length: offset(16) - offset(11),
            ..clause
        };
        assert_eq!(clauses[0], own);
    }

    #[test]
    fn finds_tail_calls() {
        // A header for eight bytes of code, and `tail.`, `call` and `ret`.
        let body = [0x22, 0xfe, 0x14, 0x28, 0x01, 0x00, 0x00, 0x06, 0x2a];
        assert!(has_tail_call(&body));
        assert!(!has_tail_call(&[0x06, 0x2a]));
    }
}
