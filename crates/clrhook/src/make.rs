//! Making C# values of what a hook returns, because only .NET code may make objects.
//!
//! The hook writes what is needed into a local variable of the method, and the method does the rest.

use std::ops::ControlFlow;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::vec;

use clr_profiler_il::{Instruction, Opcode, TypeSignature, compress_token};
use clr_profiler_sys::{ClassID, CorElementType, Token};
use thiserror::Error;

use crate::body::branch;
use crate::delegate::Delegate;
use crate::generic::Concrete;
use crate::hook::{Flow, Outcome};
use crate::layout::Layouts;
use crate::metadata::{self, Argument, Class, ClassError, CsType, Field, Method, Program};
use crate::object::{ARRAY_ELEMENTS, OBJECT, Reference, STRING_TEXT};
use crate::runtime::CallError;
use crate::types::{Changeable, Element, Type};

/// The signature of `void Fill(object, nint)`.
const FILL: &[u8] = &[
    0,
    2,
    CorElementType::ELEMENT_TYPE_VOID.0 as u8,
    CorElementType::ELEMENT_TYPE_OBJECT.0 as u8,
    CorElementType::ELEMENT_TYPE_I.0 as u8,
];
/// The signature of `int Next(nint, nint)`.
const NEXT: &[u8] = &[
    0,
    2,
    CorElementType::ELEMENT_TYPE_I4.0 as u8,
    CorElementType::ELEMENT_TYPE_I.0 as u8,
    CorElementType::ELEMENT_TYPE_I.0 as u8,
];
/// The signature of `void Discard(nint, nint)`.
const DISCARD: &[u8] = &[
    0,
    2,
    CorElementType::ELEMENT_TYPE_VOID.0 as u8,
    CorElementType::ELEMENT_TYPE_I.0 as u8,
    CorElementType::ELEMENT_TYPE_I.0 as u8,
];
/// The struct that holds several values for a constructor, each pair in one of them.
const PAIR: &str = "System.Private.CoreLib!System.ValueTuple`2";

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
    /// The method makes an array and then each element, as long as the given function has one.
    List(&'static List),
    /// It is there already as elements of an array, which the method makes for them.
    Row(&'static Row),
    /// The method makes it as another type, and then checks whether that is a `T`.
    Generic(&'static Boxing),
    /// The method makes a delegate that calls a function.
    Delegate(&'static Delegate),
    /// The method calls a constructor, or another method that returns the value.
    New(&'static Constructor),
    /// It is no value, because the method only calls another one and then goes on.
    Then(&'static Constructor),
}

/// A function that fills an object with what a [`Buffer`] at an address has, and frees that.
#[expect(unreachable_pub, reason = "`Kind` is public for the macros")]
pub type Fill = unsafe extern "C" fn(NonNull<()>, *mut ());

/// Elements that the method makes one after another.
#[derive(Debug)]
pub struct List {
    kind: Kind,
    /// Leaves what the next element of the [`Queue`] at the first address needs at the second one.
    ///
    /// It returns 0 and frees the queue if there is none.
    next: unsafe extern "C" fn(*mut (), *mut ()) -> i32,
}

/// Elements that are all in the local variable.
#[derive(Debug)]
pub struct Row {
    kind: Kind,
    count: usize,
    /// The size of one element.
    size: usize,
}

/// A value for a `T`.
#[derive(Debug)]
pub struct Boxing {
    pub(crate) kind: Kind,
    /// The type that it has, which is `object` for anything that is an object.
    pub(crate) class: &'static str,
}

/// A class with one of its constructors or a struct, as `new!` declares it, or a method from `call!`.
#[derive(Debug)]
pub struct Constructor {
    /// The full name of the class in C#, which has a colon and the name of the method behind it for `call!`.
    pub class: &'static str,
    /// The type that a method returns, if `call!` names one.
    pub result: Option<&'static str>,
    /// What the constructor or method takes, or all fields of the struct.
    pub inputs: &'static [Input],
    /// Returns where the local variable has each input, which a constant can't refer to.
    pub places: fn() -> &'static [AtomicUsize],
}

/// A parameter of a constructor, or a field of a struct.
#[derive(Debug)]
pub struct Input {
    kind: Kind,
    /// The name of the field in C#, which means nothing for a constructor.
    field: &'static str,
    /// The type as the library writes it.
    name: &'static str,
    matches: fn(CsType<'_>) -> bool,
    /// The same for a field, which can also be a number that only looks like the type in memory.
    fits: fn(CsType<'_>) -> bool,
    discard: unsafe fn(*mut ()),
}

/// What a [`Constructor`] has turned out to be in the program.
struct Found<'a> {
    /// The class, which for a method is the one that has it.
    made: Argument<'a>,
    source: Source<'a>,
}

/// Where the inputs of a [`Constructor`] go.
enum Source<'a> {
    Constructor(Method<'a>),
    /// The method to call, which takes its object first unless it is static.
    Method(Method<'a>),
    /// The fields of a struct, in the order of the inputs.
    Fields(Vec<Field<'a>>),
}

/// A variable for all inputs of a [`Constructor`], with the places of what it has.
struct Room {
    variable: Variable,
    places: Vec<usize>,
    /// The place of the new struct, if it is one.
    made: usize,
}

/// The reasons why a method can't make a value.
#[derive(Debug, Error)]
pub(crate) enum MakeError {
    #[error("{0} has no constructor that takes ({1}), but one that takes ({2})")]
    NoConstructor(&'static str, String, String),
    #[error("several constructors of {0} fit: ({1})")]
    Several(&'static str, String),
    #[error("there is no colon between the class and the method in {0}")]
    Colon(&'static str),
    #[error("the class has no method of its own for {0}")]
    NoMethod(&'static str),
    #[error("the call takes ({1}), but {0} takes ({2})")]
    Takes(&'static str, String, String),
    #[error("the call fits several overloads of {0}: ({1})")]
    Overloads(&'static str, String),
    #[error("{0} returns {1}, not {2}")]
    Result(&'static str, String, &'static str),
    #[error("{0} has type parameters of its own, so `call!` can't use it")]
    Open(&'static str),
    #[error("{class} has no field {field}, but all of these have to be declared: {all}")]
    NoField {
        class: &'static str,
        field: &'static str,
        all: String,
    },
    #[error("{0} also has other fields, and all of these have to be declared: {1}")]
    Fields(&'static str, String),
    #[error("the field {field} of {class} is of the type {cs_type}, not {rust_type}")]
    FieldType {
        class: &'static str,
        field: &'static str,
        cs_type: String,
        rust_type: &'static str,
    },
    #[error("{0} is no delegate type, so `delegate!` can't make one")]
    NoDelegate(&'static str),
    #[error(
        "the function for {class} takes ({takes}) and returns {returns}, but the delegate takes ({parameters}) and returns {result}"
    )]
    Function {
        class: &'static str,
        takes: String,
        returns: &'static str,
        parameters: String,
        result: String,
    },
    #[error("{0} is abstract, static, an interface or a delegate, so `new!` can't make one")]
    NoObjects(&'static str),
    #[error("the `T` of the method can also be a `ref struct`, which never becomes an object")]
    RefStruct,
    #[error("the method has no access to the constructor of {0}")]
    Hidden(&'static str),
    #[error("the hooked method has no access to {0}")]
    HiddenMethod(&'static str),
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
    note = "`String` makes a new string, and `Vec` a new array of anything that can be made without an object from the program",
    note = "a type from `delegate!` makes a delegate that calls a function",
    note = "for an array with such objects, there is `[T; LEN]`, as in `[Option<Str>; 2]`"
)]
pub unsafe trait Made: Sized {
    #[doc(hidden)]
    const KIND: Kind;
    /// Whether it is there already and has no objects in it.
    #[doc(hidden)]
    const PLAIN: bool = false;
    /// Its C# type where that is a `T`, which only matters if it isn't an object.
    #[doc(hidden)]
    const CLASS: &'static str = "object";

    /// Returns whether it can become a value of this type.
    #[doc(hidden)]
    fn matches(cs_type: CsType<'_>) -> bool;

    /// Returns the same for a field or an element, which only has to look the same in memory.
    #[doc(hidden)]
    fn fits(cs_type: CsType<'_>) -> bool {
        Self::matches(cs_type)
    }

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

    /// Frees what `write` has left in a local variable, for a method that makes no value of it.
    ///
    /// # Safety
    ///
    /// `place` must have what `write` has left there, which nothing may use again.
    #[doc(hidden)]
    unsafe fn discard(place: *mut ()) {
        if let Kind::New(constructor) = Self::KIND {
            // SAFETY: The caller guarantees the variable, which has all inputs.
            unsafe { constructor.discard(place, 0) };
        }
    }
}

/// A type from `call!`, whose call can also run on its own.
///
/// # Safety
///
/// Only the macros of this crate may implement it, because its kind has to be a method.
#[diagnostic::on_unimplemented(
    message = "a hook can't return an `Option` of `{Self}`",
    note = "it can return an `Option` of a type from `call!`, whose method then runs after the hook",
    note = "to replace the result of the method, return a `ControlFlow`"
)]
pub unsafe trait Called: Made {}

/// Elements for a new array or string.
#[repr(C)]
struct Buffer<T> {
    /// Comes first, because the method reads it.
    len: i32,
    elements: Vec<T>,
}

impl<T> Buffer<T> {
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
    /// The object must have room for the elements, which must be plain data.
    /// `buffer` must be from `leak` and not be used again.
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

/// Elements for a new array that the method has to make.
#[repr(C)]
struct Queue<T> {
    /// Both come first, because the method reads them.
    len: i32,
    /// The index of the element that `next` has left last.
    index: i32,
    elements: vec::IntoIter<T>,
}

impl<T: Made> Queue<T> {
    /// Returns the address of a queue, which `next` frees at its end.
    ///
    /// The program never gets the memory back if an exception keeps the method from getting there.
    ///
    /// # Panics
    ///
    /// Panics if there are more elements than an array can have.
    fn leak(elements: Vec<T>) -> *mut Self {
        Box::into_raw(Box::new(Self {
            len: i32::try_from(elements.len()).expect("the elements should fit into an array"),
            index: -1,
            elements: elements.into_iter(),
        }))
    }

    /// Leaves what the method needs for the next element at `place`, or returns 0 and frees the queue.
    ///
    /// # Safety
    ///
    /// `queue` must be from `leak` and not be used again after 0, and `place` must be in a variable for an element.
    unsafe extern "C" fn next(queue: *mut (), place: *mut ()) -> i32 {
        let queue = queue.cast::<Self>();
        // SAFETY: The caller guarantees the queue, which nothing else uses.
        let current = unsafe { &mut *queue };
        if let Some(element) = current.elements.next() {
            current.index += 1;
            // SAFETY: The caller guarantees the place.
            unsafe { element.write(place) };
            return 1;
        }
        // SAFETY: It is from `leak`, and the caller won't use it again.
        drop(unsafe { Box::from_raw(queue) });
        0
    }
}

// SAFETY: The method loads the value with its C# type, which looks the same.
unsafe impl<T: Changeable> Made for T {
    const KIND: Kind = Kind::Value;
    const PLAIN: bool = <T as Element>::PLAIN;
    const CLASS: &'static str = <T as Concrete>::CLASS;

    fn matches(cs_type: CsType<'_>) -> bool {
        <T as Type>::matches(cs_type)
    }

    fn fits(cs_type: CsType<'_>) -> bool {
        <T as Element>::fits(cs_type)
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
    const CLASS: &'static str = <Self as Concrete>::CLASS;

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

    unsafe fn discard(place: *mut ()) {
        // SAFETY: The caller guarantees the address of such a buffer.
        unsafe { free::<Buffer<u16>>(place) };
    }
}

// SAFETY: The method makes an array of the same length, and either copies the elements or makes them as well.
unsafe impl<T: Made + 'static> Made for Vec<T> {
    const KIND: Kind = if T::PLAIN {
        Kind::Array(Buffer::<T>::fill::<ARRAY_ELEMENTS>)
    } else {
        Kind::List(&List {
            kind: T::KIND,
            next: Queue::<T>::next,
        })
    };

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.element().is_some_and(T::fits)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn write(self, place: *mut ()) {
        let elements = if T::PLAIN {
            Buffer::leak(self).cast()
        } else {
            Queue::leak(self).cast()
        };
        // SAFETY: The caller guarantees room for an address.
        unsafe { place.cast::<*mut ()>().write_unaligned(elements) };
    }

    unsafe fn discard(place: *mut ()) {
        if T::PLAIN {
            // SAFETY: The caller guarantees the address of what `write` makes of plain elements.
            unsafe { free::<Buffer<T>>(place) };
        } else {
            // SAFETY: The caller guarantees the address of what `write` makes of other elements.
            unsafe { free::<Queue<T>>(place) };
        }
    }
}

// SAFETY: The method makes an array of the same length, whose elements look the same.
unsafe impl<T: Made + Element + Copy, const LEN: usize> Made for [T; LEN] {
    const KIND: Kind = if <T as Element>::PLAIN || LEN == 0 {
        Kind::Array(Buffer::<T>::fill::<ARRAY_ELEMENTS>)
    } else {
        Kind::Row(&Row {
            kind: T::KIND,
            count: LEN,
            size: size_of::<T>(),
        })
    };

    fn matches(cs_type: CsType<'_>) -> bool {
        cs_type.element().is_some_and(<T as Made>::fits)
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        <T as Made>::prepare(layouts);
    }

    unsafe fn write(self, place: *mut ()) {
        if matches!(Self::KIND, Kind::Row(_)) {
            // SAFETY: The caller guarantees room for all elements.
            unsafe { place.cast::<Self>().write_unaligned(self) };
        } else {
            let buffer = Buffer::leak(self.to_vec());
            // SAFETY: The caller guarantees room for an address.
            unsafe { place.cast::<*mut Buffer<T>>().write_unaligned(buffer) };
        }
    }

    unsafe fn discard(place: *mut ()) {
        if !matches!(Self::KIND, Kind::Row(_)) {
            // SAFETY: The caller guarantees the address of such a buffer.
            unsafe { free::<Buffer<T>>(place) };
        }
    }
}

/// Frees the buffer or queue whose address is at a place.
///
/// # Safety
///
/// The address must be from `leak` of this type, and nothing may use it again.
unsafe fn free<T>(place: *mut ()) {
    // SAFETY: The caller guarantees the address.
    let address = unsafe { place.cast::<*mut T>().read_unaligned() };
    // SAFETY: The caller guarantees that it is from `leak`.
    drop(unsafe { Box::from_raw(address) });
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

impl<T: Called> Outcome for Option<T> {
    const KIND: Kind = match T::KIND {
        Kind::New(call) => Kind::Then(call),
        _ => panic!("a type from `call!` should have a method"),
    };

    fn matches(_result: CsType<'_>) -> bool {
        // The method goes on afterwards, whatever it returns.
        true
    }

    fn prepare(layouts: &mut Layouts<'_>) {
        T::prepare(layouts);
    }

    unsafe fn flow(self, place: *mut ()) -> Flow {
        let Some(call) = self else {
            return Flow::Run;
        };
        // SAFETY: The caller guarantees the place.
        unsafe { call.write(place) };
        // For this kind, it only says that there is a call.
        Flow::Skip
    }
}

impl Input {
    /// Describes a parameter or field of type `T`, which the library writes as `name`.
    #[must_use]
    pub const fn new<T: Made>(field: &'static str, name: &'static str) -> Self {
        Self {
            kind: T::KIND,
            field,
            name,
            matches: T::matches,
            fits: T::fits,
            discard: T::discard,
        }
    }
}

impl Constructor {
    /// Frees what a hook has left for the inputs in a variable, without some at their start.
    ///
    /// # Safety
    ///
    /// The variable must have all of these inputs, which nothing may use again.
    unsafe fn discard(&self, variable: *mut (), without: usize) {
        let inputs = self.inputs.iter().zip((self.places)());
        for (input, place) in inputs.skip(without) {
            let place = variable.wrapping_byte_add(place.load(Ordering::Relaxed));
            // SAFETY: The caller guarantees the input, which the attach has put there.
            unsafe { (input.discard)(place) };
        }
    }

    /// Does the same for a method that has made only the first input.
    ///
    /// # Safety
    ///
    /// The variable must have all other inputs, which nothing may use again.
    unsafe extern "C" fn discard_others(&self, variable: *mut ()) {
        // SAFETY: The caller guarantees the same.
        unsafe { self.discard(variable, 1) };
    }

    /// Finds the class with its types, and where all inputs go.
    fn find<'a>(&self, program: &'a Program) -> Result<Found<'a>, MakeError> {
        if self.class.contains(':') {
            return self.find_method(program);
        }
        let class = program.find_instance(self.class)?.class;
        let made = program.find_argument(self.class)?;
        let source = if class.is_struct()? {
            Source::Fields(self.find_fields(program)?)
        } else if class.has_constructor()? {
            Source::Constructor(self.find_constructor(class, &made, program)?)
        } else {
            return Err(MakeError::NoObjects(self.class));
        };
        Ok(Found { made, source })
    }

    /// Finds the one overload of a method that takes the inputs.
    fn find_method<'a>(&self, program: &'a Program) -> Result<Found<'a>, MakeError> {
        let names = self.class.rsplit_once(':');
        let (class, name) = names.ok_or(MakeError::Colon(self.class))?;
        let made = program.find_argument(class)?;
        let mut methods = program.find_instance(class)?.class.methods(name)?;
        if methods.is_empty() {
            return Err(MakeError::NoMethod(self.class));
        }
        let all = describe(&methods, 0, &made, program);
        methods.retain(|method| self.fits(&parameters(program, &made, method, 0)));
        let several = describe(&methods, 0, &made, program);
        let method = methods
            .pop()
            .ok_or_else(|| MakeError::Takes(self.class, self.names(), all))?;
        if !methods.is_empty() {
            return Err(MakeError::Overloads(self.class, several));
        }
        if method.has_own_types()? {
            return Err(MakeError::Open(self.class));
        }
        if let Some(expected) = self.result {
            let result = made.parameter(program, &method.result);
            // The name can have an assembly in front, which the description never has.
            if result.describe() != expected && !result.is_named(expected) {
                let result = result.describe();
                return Err(MakeError::Result(self.class, result, expected));
            }
        }
        Ok(Found {
            made,
            source: Source::Method(method),
        })
    }

    /// Returns whether the inputs are what a method takes.
    fn fits(&self, types: &[CsType<'_>]) -> bool {
        let mut pairs = self.inputs.iter().zip(types);
        types.len() == self.inputs.len() && pairs.all(|(input, one)| (input.matches)(*one))
    }

    /// Returns the types of the inputs as the library writes them.
    fn names(&self) -> String {
        let names: Vec<_> = self.inputs.iter().map(|input| input.name).collect();
        names.join(", ")
    }

    /// Finds the fields of a struct, all of which need a value.
    fn find_fields<'a>(&self, program: &'a Program) -> Result<Vec<Field<'a>>, MakeError> {
        let layout = program.layout(&program.find_instance(self.class)?)?;
        let names: Vec<_> = layout.fields.iter().map(|one| one.name.clone()).collect();
        let (mut left, mut fields) = (layout.fields, Vec::new());
        for input in self.inputs {
            let index = left.iter().position(|one| one.name == input.field);
            let index = index.ok_or_else(|| MakeError::NoField {
                class: self.class,
                field: input.field,
                all: names.join(", "),
            })?;
            let field = left.remove(index);
            if !(input.fits)(field.cs_type(program)) {
                return Err(MakeError::FieldType {
                    class: self.class,
                    field: input.field,
                    cs_type: field.cs_type(program).describe(),
                    rust_type: input.name,
                });
            }
            fields.push(field);
        }
        if !left.is_empty() {
            return Err(MakeError::Fields(self.class, names.join(", ")));
        }
        Ok(fields)
    }

    /// Finds the one constructor that takes the inputs.
    fn find_constructor<'a>(
        &self,
        class: Class<'a>,
        made: &Argument<'a>,
        program: &'a Program,
    ) -> Result<Method<'a>, MakeError> {
        let mut methods = class.methods(".ctor")?;
        // The new object comes first, which nobody hands over.
        let all = describe(&methods, 1, made, program);
        methods.retain(|method| self.fits(&parameters(program, made, method, 1)));
        let several = describe(&methods, 1, made, program);
        let method = methods
            .pop()
            .ok_or_else(|| MakeError::NoConstructor(self.class, self.names(), all))?;
        if !methods.is_empty() {
            return Err(MakeError::Several(self.class, several));
        }
        Ok(method)
    }

    /// Returns a variable for all inputs, and for the struct if it is one.
    ///
    /// The runtime has to know where the objects are, so it is a tuple of the first input and one of the others.
    fn room(
        &self,
        found: &Found<'_>,
        user: Class<'_>,
        program: &Program,
    ) -> Result<Room, MakeError> {
        let inputs = self.inputs.iter().zip(found.types(program));
        let mut variables: Vec<_> = inputs
            .map(|(input, cs_type)| input.kind.variable(cs_type, user, program))
            .collect::<Result<_, _>>()?;
        let mut all = match variables.pop() {
            Some(last) => last,
            None => Variable::address(program)?,
        };
        let is_struct = matches!(found.source, Source::Fields(_));
        if is_struct {
            variables.insert(0, Variable::of(found.made.cs_type(program), user)?);
        }
        let mut places = vec![0; self.inputs.len().max(1) + usize::from(is_struct)];
        for (index, first) in variables.into_iter().enumerate().rev() {
            let (pair, first, rest) = first.pair(&all, user, program)?;
            places[index] = first;
            for place in &mut places[index + 1..] {
                *place += rest;
            }
            all = pair;
        }
        Ok(Room {
            variable: all,
            made: if is_struct { places.remove(0) } else { 0 },
            places,
        })
    }

    /// Returns the variable, and stores where it has each input.
    fn variable(&self, user: Class<'_>, program: &Program) -> Result<Variable, MakeError> {
        let room = self.room(&self.find(program)?, user, program)?;
        for (place, offset) in (self.places)().iter().zip(room.places) {
            place.store(offset, Ordering::Relaxed);
        }
        Ok(room.variable)
    }

    /// Returns what puts the new object or struct on the stack.
    fn make(
        &self,
        address: &[Instruction],
        user: Class<'_>,
        program: &Program,
    ) -> Result<Vec<Instruction>, MakeError> {
        let found = self.find(program)?;
        let room = self.room(&found, user, program)?;
        let at = |place: usize| {
            let place = [Instruction::ldc_i4(place as i32), Instruction::add()];
            [address, &place].concat()
        };
        let made = found.made.cs_type(program);
        let inputs = self.inputs.iter().zip(found.types(program));
        let inputs = inputs.zip(room.places);
        let mut code = Vec::new();
        match &found.source {
            Source::Constructor(method) => {
                if !method.is_visible_to(user) {
                    return Err(MakeError::Hidden(self.class));
                }
                for ((input, one), place) in inputs {
                    code.extend(input.kind.make(&at(place), one, user, program)?);
                }
                code.push(Instruction::newobj(method.token_for(made, user, program)?));
            }
            Source::Method(method) => {
                if !method.is_visible_to(user) {
                    return Err(MakeError::HiddenMethod(self.class));
                }
                for ((input, one), place) in inputs {
                    code.extend(input.kind.make(&at(place), one, user, program)?);
                }
                code.push(call(method, made, user, program)?);
            }
            Source::Fields(fields) => {
                for (((input, one), place), field) in inputs.zip(fields) {
                    code.extend(at(room.made + field.offset));
                    code.extend(input.kind.make(&at(place), one, user, program)?);
                    code.push(if one.keyword() == Some("nuint") {
                        Instruction::stind_i()
                    } else {
                        Instruction::stobj(token(one, user, program)?)
                    });
                }
                code.extend(at(room.made));
                code.push(Instruction::ldobj(token(made, user, program)?));
            }
        }
        Ok(code)
    }

    /// Returns what calls the method and drops its result, unless the object for it is null.
    fn run(
        &'static self,
        address: &[Instruction],
        user: Class<'_>,
        program: &Program,
    ) -> Result<Vec<Instruction>, MakeError> {
        let found = self.find(program)?;
        let Source::Method(method) = &found.source else {
            return Err(MakeError::Colon(self.class));
        };
        let mut code = self.make(address, user, program)?;
        if made_type(&found, method, program).keyword() != Some("void") {
            code.push(Instruction::pop());
        }
        if method.is_static() {
            return Ok(code);
        }
        let place = self.room(&found, user, program)?.places[0];
        let place = [Instruction::ldc_i4(place as i32), Instruction::add()];
        let types = found.types(program);
        let (Some(input), Some(this)) = (self.inputs.first(), types.first()) else {
            return Err(metadata::Error::Classes.into());
        };
        let object = input
            .kind
            .make(&[address, &place].concat(), *this, user, program)?;
        // The code for the object is already at the start, so the check goes right behind it.
        let rest = code.split_off(object.len());
        let mut left = vec![
            Instruction::pop(),
            Instruction::ldc_i8(ptr::from_ref(self) as i64),
            Instruction::conv_i(),
        ];
        left.extend_from_slice(address);
        left.extend([
            Instruction::conv_u(),
            Instruction::ldc_i8(Self::discard_others as *const () as i64),
            Instruction::conv_i(),
            Instruction::calli(user.module.signature_token(&program.runtime, DISCARD)?),
            branch(Opcode::BR, rest.len() as i32 + 1),
        ]);
        code.extend([
            Instruction::dup(),
            branch(Opcode::BRTRUE, left.len() as i32 + 1),
        ]);
        code.extend(left);
        code.extend(rest);
        Ok(code)
    }
}

/// Returns the type of what a method of a class returns.
fn made_type<'a>(found: &'a Found<'_>, method: &'a Method<'_>, program: &'a Program) -> CsType<'a> {
    found.made.parameter(program, &method.result)
}

/// Returns the instruction that calls a method, for which overrides of its object count as in C#.
fn call(
    method: &Method<'_>,
    owner: CsType<'_>,
    user: Class<'_>,
    program: &Program,
) -> Result<Instruction, MakeError> {
    let token = method.token_for(owner, user, program)?;
    Ok(if method.is_static() {
        Instruction::call(token)
    } else {
        Instruction::callvirt(token)
    })
}

impl Found<'_> {
    /// Returns the types of all inputs.
    fn types<'a>(&'a self, program: &'a Program) -> Vec<CsType<'a>> {
        match &self.source {
            Source::Constructor(method) => parameters(program, &self.made, method, 1),
            Source::Method(method) => parameters(program, &self.made, method, 0),
            Source::Fields(fields) => fields.iter().map(|one| one.cs_type(program)).collect(),
        }
    }
}

/// Returns the token of a type for the code of a class.
pub(crate) fn token(
    cs_type: CsType<'_>,
    user: Class<'_>,
    program: &Program,
) -> Result<Token, metadata::Error> {
    let signature = cs_type.encode(user)?;
    Ok(user.module.type_token(&program.runtime, &signature)?)
}

/// Describes the parameters of all methods, without some at their start.
fn describe(
    methods: &[Method<'_>],
    without: usize,
    made: &Argument<'_>,
    program: &Program,
) -> String {
    let describe = |method| {
        let types = parameters(program, made, method, without);
        let names: Vec<_> = types.iter().map(|one| one.describe()).collect();
        names.join(", ")
    };
    let names: Vec<_> = methods.iter().map(describe).collect();
    names.join(") or (")
}

/// Returns the types of a method's parameters, without some at their start.
fn parameters<'a>(
    program: &'a Program,
    made: &'a Argument<'_>,
    method: &'a Method<'_>,
    without: usize,
) -> Vec<CsType<'a>> {
    let parameters = method.parameters.iter().skip(without);
    parameters.map(|one| made.parameter(program, one)).collect()
}

impl Variable {
    /// Returns one for a value of a type.
    fn of(cs_type: CsType<'_>, user: Class<'_>) -> Result<Self, MakeError> {
        Ok(Self {
            signature: cs_type.encode(user)?,
            class: cs_type.load()?,
        })
    }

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
            Self::Value if cs_type.keyword() != Some("nuint") => Variable::of(cs_type, user),
            // The JIT would trust a more precise type and leave out the check of what a hook puts there.
            Self::Object => Variable::known(OBJECT[0], "object", program),
            Self::New(constructor) | Self::Then(constructor) => constructor.variable(user, program),
            Self::List(list) => Ok(list.variable(cs_type, user, program)?.0),
            Self::Row(row) => row.variable(cs_type, user, program),
            Self::Generic(boxing) => {
                let made = program.find_argument(boxing.class)?;
                boxing.kind.variable(made.cs_type(program), user, program)
            }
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
        let class = |cs_type| token(cs_type, user, program);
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
                let string = program.find("System.Private.CoreLib!System.String")?;
                let methods = string.methods(".ctor")?.into_iter();
                let mut fitting = methods.filter(|one| one.parameters[1..] == REPEATED);
                let constructor = fitting.next().ok_or(metadata::Error::Classes)?;
                let string = program.find_argument("System.Private.CoreLib!System.String")?;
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
            Self::List(list) => code.extend(list.make(address, cs_type, user, program)?),
            Self::Row(row) => code.extend(row.make(address, cs_type, user, program)?),
            Self::Generic(boxing) => {
                let made = program.find_argument(boxing.class)?;
                let made = made.cs_type(program);
                code.extend(boxing.kind.make(address, made, user, program)?);
                if !made.is_object() {
                    code.push(Instruction::box_(class(made)?));
                }
                code.push(Instruction::unbox_any(class(cs_type)?));
            }
            Self::Delegate(delegate) => {
                code.extend(delegate.make(user, program)?);
                code.push(Instruction::castclass(class(cs_type)?));
            }
            Self::New(constructor) => {
                code.extend(constructor.make(address, user, program)?);
                if cs_type.is_object() {
                    let made = constructor.result.unwrap_or(constructor.class);
                    let made = program.find_argument(made)?;
                    let made = made.cs_type(program);
                    if !made.is_object() {
                        code.push(Instruction::box_(class(made)?));
                    }
                    code.push(Instruction::castclass(class(cs_type)?));
                }
            }
            Self::Then(call) => code.extend(call.run(address, user, program)?),
        }
        Ok(code)
    }
}

/// Returns the type of a variable for the two addresses of a `Slot`.
pub(crate) fn slot(user: Class<'_>, program: &Program) -> Result<Vec<u8>, MakeError> {
    let address = Variable::address(program)?;
    let (pair, first, second) = address.clone().pair(&address, user, program)?;
    if [first, second] != [0, size_of::<usize>()] {
        return Err(metadata::Error::Classes.into());
    }
    Ok(pair.signature)
}

impl List {
    /// Returns the variable, which starts with the address of the queue, and the place for an element in it.
    fn variable(
        &self,
        cs_type: CsType<'_>,
        user: Class<'_>,
        program: &Program,
    ) -> Result<(Variable, usize), MakeError> {
        let element = cs_type.element().ok_or(metadata::Error::Classes)?;
        let element = self.kind.variable(element, user, program)?;
        let address = Variable::address(program)?;
        // The runtime puts objects first but structs last, so the element becomes part of one.
        let (element, inner, _) = element.pair(&address, user, program)?;
        let (all, queue, outer) = address.pair(&element, user, program)?;
        if queue != 0 {
            return Err(metadata::Error::Classes.into());
        }
        Ok((all, outer + inner))
    }

    /// Returns a loop that makes the array.
    fn make(
        &self,
        address: &[Instruction],
        cs_type: CsType<'_>,
        user: Class<'_>,
        program: &Program,
    ) -> Result<Vec<Instruction>, MakeError> {
        let (_, place) = self.variable(cs_type, user, program)?;
        let element = cs_type.element().ok_or(metadata::Error::Classes)?;
        let element_token = token(element, user, program)?;
        let place = [Instruction::ldc_i4(place as i32), Instruction::add()];
        let place = [address, &place].concat();
        let queue = [address, &[Instruction::ldind_i()]].concat();
        let mut one = vec![Instruction::dup()];
        one.extend_from_slice(&queue);
        one.extend([
            Instruction::ldc_i4(size_of::<i32>() as i32),
            Instruction::add(),
            Instruction::ldind_i4(),
        ]);
        one.extend(self.kind.make(&place, element, user, program)?);
        one.push(Instruction::stelem(element_token));
        let mut all = queue.clone();
        all.extend([Instruction::ldind_i4(), Instruction::newarr(element_token)]);
        let start = all.len();
        all.extend(queue);
        all.extend(place);
        all.extend([
            Instruction::conv_u(),
            Instruction::ldc_i8(self.next as *const () as i64),
            Instruction::conv_i(),
            Instruction::calli(user.module.signature_token(&program.runtime, NEXT)?),
            branch(Opcode::BRFALSE, one.len() as i32 + 2),
        ]);
        all.extend(one);
        all.push(branch(Opcode::BR, start as i32 - all.len() as i32));
        Ok(all)
    }
}

impl Row {
    /// Returns a variable that has the elements one after another, with room for up to twice as many.
    fn variable(
        &self,
        cs_type: CsType<'_>,
        user: Class<'_>,
        program: &Program,
    ) -> Result<Variable, MakeError> {
        let element = cs_type.element().ok_or(metadata::Error::Classes)?;
        let mut all = self.kind.variable(element, user, program)?;
        let mut count = 1;
        while count < self.count {
            let (pair, first, second) = all.clone().pair(&all, user, program)?;
            if [first, second] != [0, count * self.size] {
                return Err(metadata::Error::Classes.into());
            }
            all = pair;
            count *= 2;
        }
        Ok(all)
    }

    /// Returns what makes the array and puts each element there.
    fn make(
        &self,
        address: &[Instruction],
        cs_type: CsType<'_>,
        user: Class<'_>,
        program: &Program,
    ) -> Result<Vec<Instruction>, MakeError> {
        let element = cs_type.element().ok_or(metadata::Error::Classes)?;
        let element_token = token(element, user, program)?;
        let mut code = vec![
            Instruction::ldc_i4(self.count as i32),
            Instruction::newarr(element_token),
        ];
        for index in 0..self.count {
            let place = [
                Instruction::ldc_i4((index * self.size) as i32),
                Instruction::add(),
            ];
            let place = [address, &place].concat();
            code.extend([Instruction::dup(), Instruction::ldc_i4(index as i32)]);
            code.extend(self.kind.make(&place, element, user, program)?);
            code.push(Instruction::stelem(element_token));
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

    /// Counts how many of its kind are gone.
    struct Counted<'a>(&'a AtomicUsize);

    // SAFETY: No method ever makes it.
    unsafe impl Made for Counted<'static> {
        const KIND: Kind = Kind::Value;

        fn matches(_cs_type: CsType<'_>) -> bool {
            false
        }

        unsafe fn write(self, _place: *mut ()) {}
    }

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn frees_what_no_method_makes_an_object_of() {
        static GONE: AtomicUsize = AtomicUsize::new(0);
        let mut address = ptr::null_mut::<()>();
        let place = (&raw mut address).cast();
        // SAFETY: There is room for an address.
        unsafe { vec![Counted(&GONE), Counted(&GONE)].write(place) };
        assert_eq!(GONE.load(Ordering::Relaxed), 0);
        // SAFETY: The elements are still there.
        unsafe { Vec::<Counted<'static>>::discard(place) };
        assert_eq!(GONE.load(Ordering::Relaxed), 2);
        // SAFETY: There is room for an address, and Miri finds the text if it stays.
        unsafe { "text".to_owned().write(place) };
        // SAFETY: The text is still there.
        unsafe { String::discard(place) };
    }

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
