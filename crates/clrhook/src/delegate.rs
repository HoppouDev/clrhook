//! Delegates that call Rust, for which the program gets a method that a delegate can lead to.

use clr_profiler_il::{Instruction, Method, compress_data};
use clr_profiler_sys::Token;

use crate::body::{Changes, add_calls};
use crate::hook::Hook;
use crate::install::{Locals, call, fits};
use crate::layout::Layouts;
use crate::make::MakeError;
use crate::metadata::{self, Argument, Class, CsType, Program};

/// A C# delegate type with the function that `delegate!` declares for it.
#[derive(Debug)]
pub struct Delegate {
    /// The function, whose target is the full name of the type.
    pub hook: Hook,
    /// The result as the library writes it, which is empty without one.
    pub result: &'static str,
}

impl Delegate {
    /// Looks up everything that the function takes and returns.
    pub fn prepare(&self, layouts: &mut Layouts<'_>) {
        self.hook.prepare(layouts);
    }

    /// Returns what puts a new delegate on the stack.
    pub(crate) fn make(
        &'static self,
        user: Class<'_>,
        program: &Program,
    ) -> Result<Vec<Instruction>, MakeError> {
        let name = self.hook.target;
        let class = program.find_instance(name)?.class;
        if !class.is_delegate()? {
            return Err(MakeError::NoDelegate(name));
        }
        let made = program.find_argument(name)?;
        let mut constructors = class.methods(".ctor")?;
        let constructor = constructors.pop().ok_or(metadata::Error::Classes)?;
        let function = self.method(class, &made, user, program)?;
        Ok(vec![
            Instruction::ldnull(),
            Instruction::ldftn(function),
            Instruction::newobj(constructor.token_for(made.cs_type(program), user, program)?),
        ])
    }

    /// Returns a static method that calls the function, which the module of a class gets for it.
    fn method(
        &'static self,
        class: Class<'_>,
        made: &Argument<'_>,
        user: Class<'_>,
        program: &Program,
    ) -> Result<Token, MakeError> {
        let mut methods = class.methods("Invoke")?;
        let invoke = methods.pop().ok_or(metadata::Error::Classes)?;
        // The method will be in a class of its own, with access to no more than any other.
        let user = user.module.global();
        let parameters = &invoke.parameters[1..];
        let count = compress_data(parameters.len() as u32).ok_or(metadata::Error::Classes)?;
        let mut signature = [&[0], &count[..]].concat();
        for one in [&invoke.result].into_iter().chain(parameters) {
            signature.extend(made.parameter(program, one).encode(user)?);
        }
        let mut method = user.static_method(&signature)?;
        // The signature says nothing about `in`, and the delegate has one more parameter for itself.
        method.read_only.clone_from(&invoke.read_only);
        method.read_only.remove(1);
        let result = CsType::new(program, user.module, &method.result);
        let skip = self.hook.skip.filter(|skip| (skip.matches)(result));
        if !fits(&self.hook, &method, program) || skip.is_none() {
            let names: Vec<_> = self.hook.parameters.iter().map(|one| one.name).collect();
            return Err(MakeError::Function {
                class: self.hook.target,
                takes: names.join(", "),
                returns: if self.result.is_empty() {
                    "nothing"
                } else {
                    self.result
                },
                parameters: method.describe_parameters(program),
                result: result.describe(),
            });
        }
        let mut locals = Locals::new(0);
        let changes = Changes {
            before: vec![call(&self.hook, &method, program, 0, &mut locals)?],
            locals: locals.token(user.module, Token::from_raw(0), program)?,
            ..Changes::default()
        };
        // The rest only runs if the function has panicked or can't take an argument.
        let end = if result.keyword() == Some("void") {
            vec![Instruction::ret()]
        } else {
            let exception = "System.Private.CoreLib!System.InvalidOperationException";
            let mut constructors = program.find(exception)?.methods(".ctor")?.into_iter();
            let constructor = constructors.find(|one| one.parameters.len() == 1);
            let constructor = constructor.ok_or(metadata::Error::Classes)?;
            let exception = program.find_argument(exception)?;
            let constructor = constructor.token_for(exception.cs_type(program), user, program)?;
            vec![Instruction::newobj(constructor), Instruction::throw()]
        };
        let code = Method::tiny(end).map_err(metadata::Error::from)?.to_bytes();
        let code = add_calls(&code, &changes).map_err(metadata::Error::from)?;
        let key = (std::ptr::from_ref(self).addr(), 0);
        Ok(program.add_method(user.module, key, &signature, &code)?)
    }
}
