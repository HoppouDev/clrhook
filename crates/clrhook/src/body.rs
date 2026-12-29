//! Adds calls of hooks to the body of a method.

use clr_profiler_il::{Error, ErrorKind, Instruction, MethodEditor, Opcode};
use clr_profiler_sys::Token;

/// A call of a hook.
#[derive(Clone, Debug)]
pub(crate) struct Call {
    pub(crate) function: *const (),
    pub(crate) signature: Token,
    /// What to hand over for each argument of the method.
    pub(crate) arguments: Vec<Load>,
    /// Whether the function returns a [`Flow`](crate::Flow).
    pub(crate) can_skip: bool,
}

/// What a method hands over for one of its arguments.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Load {
    /// The argument itself.
    Value,
    /// The address of the argument.
    Address,
}

/// Returns the body of a method with the calls added.
pub(crate) fn add_calls(body: &[u8], calls: &[Call]) -> Result<Vec<u8>, Error> {
    let mut editor = MethodEditor::parse(body)?;
    // The last call goes in first, so that each one can jump to what follows it.
    for call in calls.iter().rev() {
        // Jumps back to the first instruction still lead there, so they don't repeat the calls.
        let next = editor.labels().next().ok_or(ErrorKind::InvalidCil)?;
        editor.insert_before(next, call.instructions())?;
        if call.can_skip {
            // `Flow::Run` is 0.
            editor.insert_branch_before(next, Opcode::BRFALSE, next)?;
            editor.insert_before(next, [Instruction::ret()])?;
        }
        // All arguments and the function are on the stack at once.
        let needed = call.arguments.len() as u16 + 1;
        editor.set_max_stack(editor.max_stack().max(needed));
    }
    editor.emit()
}

impl Call {
    fn instructions(&self) -> Vec<Instruction> {
        let load = |(index, load): (u16, &Load)| match load {
            Load::Value => Instruction::ldarg(index),
            Load::Address => Instruction::ldarga(index),
        };
        let mut instructions: Vec<_> = (0..).zip(&self.arguments).map(load).collect();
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

    use clr_profiler_il::Method;

    use super::*;

    fn call(arguments: &[Load]) -> Call {
        Call {
            function: ptr::without_provenance(0x1234),
            signature: Token::from_raw(0x1100_0001),
            arguments: arguments.to_vec(),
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
        let arguments = [Load::Value, Load::Address];
        let body = add_calls(&[0x06, 0x2a], &[call(&[]), call(&arguments)]).unwrap();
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
        let body = add_calls(&[0x06, 0x2a], &[skip, call(&[])]).unwrap();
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
        let body = add_calls(&[0x06, 0x2a], &[call(&[Load::Value; 20])]).unwrap();
        assert_eq!(Method::parse(&body).unwrap().header.max_stack(), 21);
    }

    #[test]
    fn keeps_a_loop_to_the_start_out_of_the_call() {
        // A header for five bytes of code, and `ldarg.0`, `brtrue.s` to the start, `nop` and `ret`.
        let body = [0x16, 0x02, 0x2d, 0xfd, 0x00, 0x2a];
        let body = add_calls(&body, &[call(&[Load::Value])]).unwrap();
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
}
