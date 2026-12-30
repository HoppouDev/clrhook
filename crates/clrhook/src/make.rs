//! Making C# values of what a hook returns, because only .NET code may make objects.
//!
//! The hook writes what is needed into a local variable of the method, and the method does the rest.

use std::ops::ControlFlow;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};

use clr_profiler_il::{Instruction, TypeSignature, compress_token};
use clr_profiler_sys::{ClassID, CorElementType, Token};
use thiserror::Error;

use crate::hook::{Flow, Outcome};
use crate::layout::Layouts;
use crate::metadata::{self, Argument, Class, ClassError, CsType, Method, Program};
use crate::object::{ARRAY_ELEMENTS, OBJECT, Reference, STRING_TEXT};
use crate::runtime::CallError;
use crate::types::{Changeable, Type, Value};

/// The signature of `void Fill(object, nint)`.
const FILL: &[u8] = &[
    0,
    2,
    CorElementType::ELEMENT_TYPE_VOID.0 as u8,
    CorElementType::ELEMENT_TYPE_OBJECT.0 as u8,
    CorElementType::ELEMENT_TYPE_I.0 as u8,
];
/// The struct that holds several values for a constructor, each pair in one of them.
const PAIR: &str = "System.ValueTuple`2";

/// How the method makes a C# value.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// Not at all, because the method always goes on.
    Run,
    /// Not at all, because the method has no result.
    Nothing,
    /// It is there already, with objects in it whose classes the method has to check.
    Value,
    /// It is an object, whose class the method has to check.
    Object,
    /// The method makes a string, which the given function fills.
    Text(Fill),
    /// The method makes an array, which the given function fills.
    Array(Fill),
    /// The method calls a constructor.
    New(&'static Constructor),
}

/// A function that fills an object with what a [`Buffer`] at an address has, and frees that.
#[expect(unreachable_pub, reason = "`Kind` is public for the macros")]
pub type Fill = unsafe extern "C" fn(NonNull<()>, *mut ());

/// A constructor, as `new!` declares it.
#[derive(Debug)]
pub struct Constructor {
    /// The full name of the class in C#.
    pub class: &'static str,
    /// What the constructor takes.
    pub inputs: &'static [Input],
    /// Returns where the local variable has each input, which a constant can't refer to.
    pub places: fn() -> &'static [AtomicUsize],
}

/// A parameter of a constructor.
#[derive(Debug)]
pub struct Input {
    kind: Kind,
    /// The type as the library writes it.
    name: &'static str,
    matches: fn(CsType<'_>) -> bool,
}

/// The reasons why a method can't make a value.
#[derive(Debug, Error)]
pub(crate) enum MakeError {
    #[error("{0} has no constructor that takes ({1}), but one that takes ({2})")]
    NoConstructor(&'static str, String, String),
    #[error("several constructors of {0} fit: ({1})")]
    Several(&'static str, String),
    #[error(
        "{0} is abstract, static, an interface, a delegate or a struct, so `new!` can't make one"
    )]
    NoObjects(&'static str),
    #[error("the method has no access to the constructor of {0}")]
    Hidden(&'static str),
    #[error(transparent)]
    Call(#[from] CallError),
    #[error(transparent)]
    Class(#[from] ClassError),
    #[error(transparent)]
    Metadata(#[from] metadata::Error),
}

/// A local variable in which a hook leaves what the method needs.
#[derive(Clone)]
pub(crate) struct Variable {
    /// The bytes of its type in a signature.
    pub(crate) signature: Vec<u8>,
    class: ClassID,
}

/// A Rust type that stands for a new C# value, as the result of a method or for a constructor.
///
/// # Safety
///
/// Only the macros of this crate may implement it, because .NET code relies on every item.
#[diagnostic::on_unimplemented(
    message = "a hook can't make a C# value of `{Self}`",
    note = "it can return numbers, `bool`, types from `value!`, objects as an `Option` such as `Option<Str>`, and types from `new!`",
    note = "`String` makes a new string, and `Vec` a new array of numbers or plain structs"
)]
pub unsafe trait Made: Sized {
    #[doc(hidden)]
    const KIND: Kind;

    /// Returns whether it can become a value of this type.
    #[doc(hidden)]
    fn matches(cs_type: CsType<'_>) -> bool;

    /// Looks up the classes and structs that it consists of in the program.
    #[doc(hidden)]
    fn prepare(_layouts: &mut Layouts<'_>) {}

    /// Leaves what the method needs in a local variable.
    ///
    /// # Safety
    ///
    /// `place` must be in a variable that is made for this type, after `prepare` has found no problem.
    #[doc(hidden)]
    unsafe fn write(self, place: *mut ());
}

/// Elements for a new array or string.
#[repr(C)]
struct Buffer<T> {
    /// Comes first, because the method reads it.
    len: i32,
    elements: Vec<T>,
}

impl<T: Copy> Buffer<T> {
    /// Returns the address of the elements, which the program frees with `fill`.
    ///
    /// # Panics
    ///
    /// Panics if there are more than a string or array can have.
    fn leak(elements: Vec<T>) -> *mut Self {
        let len = i32::try_from(elements.len()).expect("the elements should fit into an object");
        Box::into_raw(Box::new(Self { len, elements }))
    }

    /// Fills a new object, whose elements start `OFFSET` bytes behind its address.
    ///
    /// # Safety
    ///
    /// The object must have room for the elements, and `buffer` must be from `leak` and not be used again.
    unsafe extern "C" fn fill<const OFFSET: usize>(object: NonNull<()>, buffer: *mut ()) {
        // SAFETY: The caller guarantees a buffer from `leak`.
        let buffer = unsafe { Box::from_raw(buffer.cast::<Self>()) };
        // SAFETY: The caller guarantees that the object goes beyond its start.
        let target = unsafe { object.byte_add(OFFSET) }.cast::<T>();
        let elements = &buffer.elements;
        // SAFETY: The caller guarantees the room, and nothing else knows the new object yet.
        unsafe {
            target.copy_from_nonoverlapping(NonNull::from(&elements[..]).cast(), elements.len())
        };
    }
}

// SAFETY: The method loads the value with its C# type, which looks the same.
unsafe impl<T: Changeable> Made for T {
    const KIND: Kind = Kind::Value;

    fn matches(cs_type: CsType<'_>) -> bool {
        <T as Type>::matches(cs_type)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        <T as Type>::prepare(layouts);
    }

    unsafe fn write(self, place: *mut ()) {
        // SAFETY: The caller guarantees room for this type.
        unsafe { place.cast::<T>().write_unaligned(self) };
    }
}

// SAFETY: A `bool` is a byte in C# as well.
unsafe impl Made for bool {
    const KIND: Kind = Kind::Value;

    fn matches(cs_type: CsType<'_>) -> bool {
        <Self as Type>::matches(cs_type)
    }

    unsafe fn write(self, place: *mut ()) {
        // SAFETY: The caller guarantees room for a byte.
        unsafe { place.cast::<u8>().write(self.into()) };
    }
}

// SAFETY: The method checks the class of the object, whose address is all that such an `Option` is.
unsafe impl<T: Reference> Made for Option<T> {
    const KIND: Kind = Kind::Object;

    fn matches(cs_type: CsType<'_>) -> bool {
        // A `class!` type can also stand for a struct, which isn't an object.
        cs_type.is_object() && T::matches(cs_type)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn write(self, place: *mut ()) {
        // SAFETY: The caller guarantees room for an object.
        unsafe { place.cast::<Self>().write_unaligned(self) };
    }
}

// SAFETY: The method makes a string of the same length.
unsafe impl Made for String {
    const KIND: Kind = Kind::Text(Buffer::<u16>::fill::<STRING_TEXT>);

    fn matches(cs_type: CsType<'_>) -> bool {
        matches!(cs_type.keyword(), Some("string" | "object"))
    }

    unsafe fn write(self, place: *mut ()) {
        let buffer = Buffer::leak(self.encode_utf16().collect());
        // SAFETY: The caller guarantees room for an address.
        unsafe { place.cast::<*mut Buffer<u16>>().write_unaligned(buffer) };
    }
}

// SAFETY: The method makes an array of the same length, whose elements look the same.
unsafe impl<T: Value> Made for Vec<T> {
    const KIND: Kind = Kind::Array(Buffer::<T>::fill::<ARRAY_ELEMENTS>);

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.element().is_some_and(T::fits)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn write(self, place: *mut ()) {
        // SAFETY: The caller guarantees room for an address.
        unsafe {
            place
                .cast::<*mut Buffer<T>>()
                .write_unaligned(Buffer::leak(self));
        };
    }
}

impl<T: Made> Outcome for ControlFlow<T> {
    const KIND: Kind = T::KIND;

    fn matches(result: CsType<'_>) -> bool {
        T::matches(result)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn flow(self, place: *mut ()) -> Flow {
        match self {
            Self::Continue(()) => Flow::Run,
            Self::Break(result) => {
                // SAFETY: The caller guarantees the place.
                unsafe { result.write(place) };
                Flow::Skip
            }
        }
    }
}

impl Input {
    /// Describes a parameter of type `T`, which the library writes as `name`.
    #[must_use]
    pub const fn new<T: Made>(name: &'static str) -> Self {
        Self {
            kind: T::KIND,
            name,
            matches: T::matches,
        }
    }
}

impl Constructor {
    /// Finds the class with its types, and the one constructor that takes the inputs.
    fn find<'a>(&self, program: &'a Program) -> Result<(Argument<'a>, Method<'a>), MakeError> {
        let class = program.find_instance(self.class)?.class;
        let made = program.find_argument(self.class)?;
        if !class.has_constructor()? {
            return Err(MakeError::NoObjects(self.class));
        }
        let describe = |methods: &[Method<'_>]| {
            let describe = |method| {
                let types = types(program, &made, method);
                let names: Vec<_> = types.iter().map(|one| one.describe()).collect();
                names.join(", ")
            };
            let names: Vec<_> = methods.iter().map(describe).collect();
            names.join(") or (")
        };
        let mut methods = class.methods(".ctor")?;
        let all = describe(&methods);
        methods.retain(|method| {
            let types = types(program, &made, method);
            let mut pairs = self.inputs.iter().zip(&types);
            types.len() == self.inputs.len() && pairs.all(|(input, one)| (input.matches)(*one))
        });
        let several = describe(&methods);
        let method = methods.pop().ok_or_else(|| {
            let names: Vec<_> = self.inputs.iter().map(|input| input.name).collect();
            MakeError::NoConstructor(self.class, names.join(", "), all)
        })?;
        if !methods.is_empty() {
            return Err(MakeError::Several(self.class, several));
        }
        Ok((made, method))
    }

    /// Returns a variable for all inputs, and stores where it has each of them.
    ///
    /// The runtime has to know where the objects are, so it is a tuple of the first input and one of the others.
    fn variable(&self, user: Class<'_>, program: &Program) -> Result<Variable, MakeError> {
        let (made, method) = self.find(program)?;
        let types = types(program, &made, &method);
        let variables = self.inputs.iter().zip(types);
        let mut variables: Vec<_> = variables
            .map(|(input, cs_type)| input.kind.variable(cs_type, user, program))
            .collect::<Result<_, _>>()?;
        let mut all = match variables.pop() {
            Some(last) => last,
            None => Variable::address(program)?,
        };
        let mut places = vec![0; self.inputs.len()];
        for (index, first) in variables.into_iter().enumerate().rev() {
            let (pair, first, rest) = first.pair(&all, user, program)?;
            places[index] = first;
            for place in &mut places[index + 1..] {
                *place += rest;
            }
            all = pair;
        }
        for (place, offset) in (self.places)().iter().zip(places) {
            place.store(offset, Ordering::Relaxed);
        }
        Ok(all)
    }
}

/// Returns the types of a constructor's parameters behind the new object.
fn types<'a>(
    program: &'a Program,
    made: &'a Argument<'_>,
    method: &'a Method<'_>,
) -> Vec<CsType<'a>> {
    let parameters = method.parameters.iter().skip(1);
    parameters.map(|one| made.parameter(program, one)).collect()
}

impl Variable {
    /// Returns one for an address outside of what the garbage collector moves.
    fn address(program: &Program) -> Result<Self, MakeError> {
        Self::known(CorElementType::ELEMENT_TYPE_I.0 as u8, "nint", program)
    }

    fn known(element: u8, keyword: &str, program: &Program) -> Result<Self, MakeError> {
        let class = program.find_argument(keyword)?.cs_type(program).load()?;
        let signature = vec![element];
        Ok(Self { signature, class })
    }

    /// Returns one that has two variables in it, with their places there.
    fn pair(
        self,
        other: &Self,
        user: Class<'_>,
        program: &Program,
    ) -> Result<(Self, usize, usize), MakeError> {
        let tuple = program.find(PAIR)?;
        let token = tuple.token_for(user, program)?;
        let token = compress_token(token).ok_or(metadata::Error::Classes)?;
        let start = [
            CorElementType::ELEMENT_TYPE_GENERICINST.0 as u8,
            CorElementType::ELEMENT_TYPE_VALUETYPE.0 as u8,
        ];
        let class = tuple.load(&program.runtime, &[self.class, other.class])?;
        let signature = [&start[..], &token, &[2], &self.signature, &other.signature].concat();
        let place = |name| program.place(class, name);
        let (first, second) = (place("Item1")?, place("Item2")?);
        Ok((Self { signature, class }, first, second))
    }
}

impl Kind {
    /// Returns the variable for what a method needs to make a value of a type.
    pub(crate) fn variable(
        self,
        cs_type: CsType<'_>,
        user: Class<'_>,
        program: &Program,
    ) -> Result<Variable, MakeError> {
        match self {
            // A pointer can't be part of a tuple, but looks the same as an address.
            Self::Value if cs_type.keyword() != Some("nuint") => Ok(Variable {
                signature: cs_type.encode(user)?,
                class: cs_type.load()?,
            }),
            // The JIT would trust a more precise type and leave out the check of what a hook puts there.
            Self::Object => Variable::known(OBJECT[0], "object", program),
            Self::New(constructor) => constructor.variable(user, program),
            _ => Variable::address(program),
        }
    }

    /// Returns what puts a value of a type on the stack, for which `address` puts that of the variable there.
    pub(crate) fn make(
        self,
        address: &[Instruction],
        cs_type: CsType<'_>,
        user: Class<'_>,
        program: &Program,
    ) -> Result<Vec<Instruction>, MakeError> {
        let class = |cs_type: CsType<'_>| -> Result<Token, metadata::Error> {
            let signature = cs_type.encode(user)?;
            Ok(user.module.type_token(&program.runtime, &signature)?)
        };
        // Both start with the length of what the function copies.
        let len = || {
            let len = [Instruction::ldind_i(), Instruction::ldind_i4()];
            address.iter().cloned().chain(len)
        };
        let mut code = Vec::new();
        match self {
            Self::Run | Self::Nothing => {}
            Self::Value => {
                code.extend(checks(address, cs_type, user, program)?);
                code.extend_from_slice(address);
                code.push(if cs_type.keyword() == Some("nuint") {
                    Instruction::ldind_i()
                } else {
                    Instruction::ldobj(class(cs_type)?)
                });
            }
            Self::Object => {
                code.extend_from_slice(address);
                code.push(Instruction::ldind_ref());
                code.push(Instruction::castclass(class(cs_type)?));
            }
            Self::Text(fill) => {
                let string = program.find("System.String")?;
                let methods = string.methods(".ctor")?.into_iter();
                let mut fitting = methods.filter(|one| one.parameters[1..] == REPEATED);
                let constructor = fitting.next().ok_or(metadata::Error::Classes)?;
                let string = program.find_argument("System.String")?;
                let constructor = constructor.token_for(string.cs_type(program), user, program)?;
                code.push(Instruction::ldc_i4(0));
                code.extend(len());
                code.push(Instruction::newobj(constructor));
                code.extend(call_fill(fill, address, user, program)?);
            }
            Self::Array(fill) => {
                let element = cs_type.element().ok_or(metadata::Error::Classes)?;
                code.extend(len());
                code.push(Instruction::newarr(class(element)?));
                code.extend(call_fill(fill, address, user, program)?);
            }
            Self::New(constructor) => {
                let (made, method) = constructor.find(program)?;
                if !method.is_visible_to(user) {
                    return Err(MakeError::Hidden(constructor.class));
                }
                let types = types(program, &made, &method);
                let places = (constructor.places)().iter();
                for ((input, one), place) in constructor.inputs.iter().zip(types).zip(places) {
                    let place = place.load(Ordering::Relaxed) as i32;
                    let address = [address, &[Instruction::ldc_i4(place), Instruction::add()]];
                    code.extend(input.kind.make(&address.concat(), one, user, program)?);
                }
                let token = method.token_for(made.cs_type(program), user, program)?;
                code.push(Instruction::newobj(token));
                code.push(Instruction::castclass(class(cs_type)?));
            }
        }
        Ok(code)
    }
}

/// The parameters of the constructor that makes a string of one character.
const REPEATED: [TypeSignature; 2] = [
    TypeSignature::Primitive(CorElementType::ELEMENT_TYPE_CHAR.0 as u8),
    TypeSignature::Primitive(CorElementType::ELEMENT_TYPE_I4.0 as u8),
];

/// Returns what checks the classes of all objects in a struct at an address.
pub(crate) fn checks(
    address: &[Instruction],
    cs_type: CsType<'_>,
    user: Class<'_>,
    program: &Program,
) -> Result<Vec<Instruction>, metadata::Error> {
    let mut code = Vec::new();
    for (offset, signature) in cs_type.objects(user)? {
        code.extend_from_slice(address);
        // The JIT knows nothing about an object that it finds like this, so it can't leave out the check.
        code.extend([
            Instruction::ldc_i4(offset as i32),
            Instruction::add(),
            Instruction::ldind_ref(),
            Instruction::castclass(user.module.type_token(&program.runtime, &signature)?),
            Instruction::pop(),
        ]);
    }
    Ok(code)
}

/// Returns the call of a function that fills the object on the stack, which stays there.
fn call_fill(
    fill: Fill,
    address: &[Instruction],
    user: Class<'_>,
    program: &Program,
) -> Result<Vec<Instruction>, metadata::Error> {
    let mut code = vec![Instruction::dup()];
    code.extend_from_slice(address);
    code.extend([
        Instruction::ldind_i(),
        Instruction::ldc_i8(fill as *const () as i64),
        Instruction::conv_i(),
        Instruction::calli(user.module.signature_token(&program.runtime, FILL)?),
    ]);
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_an_object_behind_its_start() {
        let mut object = [7_u32; 5];
        let buffer = Buffer::leak(vec![1_u32, 2]);
        // SAFETY: The buffer is from `leak`.
        let len = unsafe { buffer.cast::<i32>().read() };
        assert_eq!(len, 2);
        // SAFETY: The array has room for two numbers after 8 bytes.
        unsafe { Buffer::<u32>::fill::<8>(NonNull::from(&mut object).cast(), buffer.cast()) };
        assert_eq!(object, [7, 7, 1, 2, 7]);
        let empty = Buffer::<u32>::leak(Vec::new());
        // SAFETY: Nothing has to fit into the array.
        unsafe { Buffer::<u32>::fill::<20>(NonNull::from(&mut object).cast(), empty.cast()) };
        assert_eq!(object, [7, 7, 1, 2, 7]);
    }
}
