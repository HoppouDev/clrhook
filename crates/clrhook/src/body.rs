//! Adds calls of hooks to the body of a method.

use clr_profiler_il::{Error, ErrorKind, Instruction, Method, MethodEditor, Opcode};
use clr_profiler_sys::Token;

/// The flag in the first byte of a large header that makes local variables start as zero.
const ZEROED: u8 = 0x10;

/// A call of a hook.
#[derive(Clone, Debug)]
pub(crate) struct Call {
    pub(crate) function: *const (),
    pub(crate) signature: Token,
    /// What puts the arguments of the function on the stack.
    pub(crate) loads: Vec<Instruction>,
    /// Whether the function returns a [`Flow`](crate::Flow).
    pub(crate) can_skip: bool,
}

/// Returns the body of a method with calls added at its start and where it returns.
///
/// `locals` is the new signature of its local variables, if the calls need one of their own.
pub(crate) fn add_calls(
    body: &[u8],
    before: &[Call],
    after: &[Call],
    locals: Option<Token>,
) -> Result<Vec<u8>, Error> {
    let mut editor = MethodEditor::parse(body)?;
    if let Some(locals) = locals {
        // A small header has no such flag, but also no variables that could need it.
        editor.set_local_signature(locals, body[0] & ZEROED != 0);
    }
    if !after.is_empty() {
        let instructions = Method::parse(body)?.instructions;
        let returns: Vec<_> = editor
            .labels()
            .zip(instructions)
            .filter(|(_, instruction)| instruction.opcode == Opcode::RET)
            .collect();
        for (label, _) in returns {
            // Jumps to the old `ret` lead to what replaces it.
            editor.replace(label, Instruction::nop())?;
            let calls = after.iter().flat_map(Call::instructions);
            editor.insert_after(label, calls.chain([Instruction::ret()]))?;
        }
    }
    // The last call goes in first, so that each one can jump to what follows it.
    for call in before.iter().rev() {
        // Jumps back to the first instruction still lead there, so they don't repeat the calls.
        let next = editor.labels().next().ok_or(ErrorKind::InvalidCil)?;
        editor.insert_before(next, call.instructions())?;
        if call.can_skip {
            // `Flow::Run` is 0.
            editor.insert_branch_before(next, Opcode::BRFALSE, next)?;
            editor.insert_before(next, [Instruction::ret()])?;
        }
    }
    // The function is on the stack with its arguments, and the result of the method below them.
    let loads = before.iter().chain(after).map(|call| call.loads.len());
    let needed = loads.max().unwrap_or(0) as u16 + 2;
    editor.set_max_stack(editor.max_stack().max(needed));
    editor.emit()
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
            can_skip: false,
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
        let body = add_calls(&[0x06, 0x2a], &[call(&[]), call(&loads)], &[], None).unwrap();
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
            can_skip: true,
            ..call(&[])
        };
        let body = add_calls(&[0x06, 0x2a], &[skip, call(&[])], &[], None).unwrap();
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
    fn makes_room_for_every_argument() {
        let loads = vec![Instruction::ldarg(0); 20];
        let body = add_calls(&[0x06, 0x2a], &[], &[call(&loads)], None).unwrap();
        assert_eq!(Method::parse(&body).unwrap().header.max_stack(), 22);
    }

    #[test]
    fn keeps_a_loop_to_the_start_out_of_the_call() {
        // A header for five bytes of code, and `ldarg.0`, `brtrue.s` to the start, `nop` and `ret`.
        let body = [0x16, 0x02, 0x2d, 0xfd, 0x00, 0x2a];
        let body = add_calls(&body, &[call(&[Instruction::ldarg(0)])], &[], None).unwrap();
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
            can_skip: true,
            ..call(&[])
        };
        let body = add_calls(&body, &[skip], &[call(&[Instruction::dup()])], None).unwrap();
        let before = [
            Opcode::LDC_I8,
            Opcode::CONV_I,
            Opcode::CALLI,
            Opcode::BRFALSE,
            Opcode::RET,
        ];
        let after = [
            Opcode::NOP,
            Opcode::DUP,
            Opcode::LDC_I8,
            Opcode::CONV_I,
            Opcode::CALLI,
            Opcode::RET,
        ];
        let own = [Opcode::LDARG_0, Opcode::BRFALSE_S];
        assert_eq!(opcodes(&body), [&before[..], &own, &after, &after].concat());
        // The jump leads past the first of both, which has 18 bytes.
        let method = Method::parse(&body).unwrap();
        assert_eq!(
            format!("{:?}", method.instructions[6].operand),
            "ShortInlineBrTarget(18)"
        );
    }

    #[test]
    fn finds_tail_calls() {
        // A header for eight bytes of code, and `tail.`, `call` and `ret`.
        let body = [0x22, 0xfe, 0x14, 0x28, 0x01, 0x00, 0x00, 0x06, 0x2a];
        assert!(has_tail_call(&body));
        assert!(!has_tail_call(&[0x06, 0x2a]));
    }
}
