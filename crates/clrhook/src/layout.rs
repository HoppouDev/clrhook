//! Looks up the classes and structs that a library declares.

use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicUsize, Ordering};

use thiserror::Error;

use crate::generic::Boxed;
use crate::metadata::{self, ClassError, CsType, Layout, Program, is_open};
use crate::object::Object;
use crate::types::{Element, Scope, Type, Value};

/// A struct with all of its fields, as `value!` declares it.
#[derive(Debug)]
pub struct Declaration {
    /// The full name in C#.
    pub class: &'static str,
    /// The size in Rust.
    pub size: usize,
    /// All fields, with their places in Rust.
    pub fields: &'static [(Field, usize)],
}

/// A class or struct with the fields that a library reads, as `class!` declares it.
#[derive(Debug)]
pub struct View {
    /// The full name in C#.
    pub class: &'static str,
    /// The ID that objects start with, or 0 for a struct, which has none.
    pub id: AtomicUsize,
    /// The fields, with room for their places.
    pub fields: &'static [(Field, &'static AtomicUsize)],
}

/// A field, as a library declares it.
#[derive(Debug)]
pub struct Field {
    /// The name in C#, where a property counts as a field.
    name: &'static str,
    /// The type as the library writes it.
    rust_type: &'static str,
    fits: fn(CsType<'_>) -> bool,
    prepare: fn(&mut Layouts<'_>),
}

/// The reasons why a declaration is wrong.
#[derive(Debug, Error)]
enum LayoutError {
    #[error("there is no field {0}, or it is static")]
    NoField(&'static str),
    #[error("the field {name} is of the type {cs_type}, not {rust_type}")]
    FieldType {
        name: &'static str,
        cs_type: String,
        rust_type: &'static str,
    },
    #[error("all fields have to be declared in this order: {0}")]
    Fields(String),
    #[error("it has a layout that Rust can't repeat, so declare it with `class!`")]
    Places,
    #[error("it takes {0} bytes in C# and {1} in Rust, so put `#[repr(align(8))]` in front of it")]
    Size(usize, usize),
    #[error("it is no struct, so declare it with `class!`")]
    NoStruct,
    #[error("it is an interface, which has no fields, so use `Object`")]
    Interface,
    #[error("generic classes aren't possible, so use `Object`")]
    Generic,
    #[error(transparent)]
    Class(#[from] ClassError),
    #[error(transparent)]
    Metadata(#[from] metadata::Error),
}

/// The declarations that a library uses, with all that is wrong with them.
#[expect(
    missing_debug_implementations,
    reason = "the runtime's interfaces have none"
)]
pub struct Layouts<'a> {
    program: &'a Program,
    /// The addresses of those that have had their turn.
    done: Vec<*const ()>,
    pub(crate) problems: Vec<String>,
}

impl Field {
    /// Describes a field of a `value!` struct of plain data.
    #[must_use]
    pub const fn stored<'call, T: Value + Type<During<'call> = T>>(
        name: &'static str,
        rust_type: &'static str,
    ) -> Self {
        Self::held::<'call, T>(name, rust_type)
    }

    /// Describes a field of a `value!` struct with objects, which must not outlive the call.
    #[must_use]
    pub const fn held<'call, T: Element + Type<During<'call> = T>>(
        name: &'static str,
        rust_type: &'static str,
    ) -> Self {
        Self {
            name,
            rust_type,
            fits: T::fits,
            prepare: T::prepare,
        }
    }

    /// Describes a field that a `class!` type reads.
    #[must_use]
    pub const fn read<T: Type>(name: &'static str, rust_type: &'static str) -> Self {
        Self {
            name,
            rust_type,
            fits: T::matches,
            prepare: T::prepare,
        }
    }

    /// Returns the place of the field in the program.
    fn find(&self, layout: &Layout<'_>, program: &Program) -> Result<usize, LayoutError> {
        let mut fields = layout.fields.iter();
        let field = fields
            .find(|field| field.name == self.name)
            .ok_or(LayoutError::NoField(self.name))?;
        // Only an argument or a result that is a `T` becomes an object, but a field can hold a number.
        let cs_type = field.cs_type(program);
        if cs_type.is_parameter() || !(self.fits)(cs_type) {
            return Err(LayoutError::FieldType {
                name: self.name,
                cs_type: cs_type.describe(),
                rust_type: self.rust_type,
            });
        }
        Ok(field.offset)
    }
}

impl View {
    /// Returns the object that a method has handed over, unless it is null or of another class.
    ///
    /// # Safety
    ///
    /// `address` must be null or lead to an object, or to the struct if the view is for one.
    pub unsafe fn load<'call>(
        &self,
        address: Option<NonNull<()>>,
        scope: Scope<'call>,
    ) -> Option<Object<'call>> {
        let object = Object::new(address?, scope);
        let id = self.id.load(Ordering::Relaxed);
        (id == 0 || object.is_a(id)).then_some(object)
    }

    /// Returns the object that a field leads to, unless it is null or of another class.
    ///
    /// # Safety
    ///
    /// `place` must be the address of a field with an object, or of the struct if the view is for one.
    pub unsafe fn read<'call>(
        &self,
        place: NonNull<()>,
        scope: Scope<'call>,
    ) -> Option<Object<'call>> {
        if self.id.load(Ordering::Relaxed) == 0 {
            return Some(Object::new(place, scope));
        }
        // SAFETY: The caller guarantees a field with an object.
        let object = unsafe { Object::read(place, scope) }?;
        object
            .is_a(self.id.load(Ordering::Relaxed))
            .then_some(object)
    }
}

impl<'a> Layouts<'a> {
    pub(crate) fn new(program: &'a Program) -> Self {
        Self {
            program,
            done: Vec::new(),
            problems: Vec::new(),
        }
    }

    /// Compares a struct and all structs inside of it with those of the program.
    pub fn compare(&mut self, declaration: &'static Declaration) {
        if self.is_new(declaration) {
            let result = compare(declaration, self.program);
            self.finish(declaration.class, result, declaration.fields);
        }
    }

    /// Finds the fields of a view and of all views that it leads to.
    pub fn locate(&mut self, view: &'static View) {
        if self.is_new(view) {
            let result = locate(view, self.program);
            self.finish(view.class, result, view.fields);
        }
    }

    /// Looks up the class of a value that can be of any.
    pub(crate) fn find_boxed(&mut self, class: &str, boxed: &Boxed) {
        if let Err(error) = boxed.find(class, self.program) {
            let problem = format!("{class}: {error}");
            // The declaration of the class can have the same problem.
            if !self.problems.contains(&problem) {
                self.problems.push(problem);
            }
        }
    }

    /// Returns whether it is the first time for a declaration, which can lead to itself.
    fn is_new<T>(&mut self, declaration: &'static T) -> bool {
        let address = ptr::from_ref(declaration).cast();
        let is_new = !self.done.contains(&address);
        self.done.push(address);
        is_new
    }

    fn finish<T>(
        &mut self,
        class: &str,
        result: Result<Vec<LayoutError>, LayoutError>,
        fields: &[(Field, T)],
    ) {
        let errors = result.unwrap_or_else(|error| vec![error]);
        let problems = errors.iter().map(|error| format!("{class}: {error}"));
        self.problems.extend(problems);
        for (field, _) in fields {
            (field.prepare)(self);
        }
    }
}

/// Returns every difference between a struct and its declaration.
fn compare(declaration: &Declaration, program: &Program) -> Result<Vec<LayoutError>, LayoutError> {
    let instance = program.find_instance(declaration.class)?;
    if !instance.class.is_struct().map_err(metadata::Error::from)? {
        return Err(LayoutError::NoStruct);
    }
    if is_open(declaration.class) {
        return Err(ClassError::NoTypes(declaration.class.to_owned()).into());
    }
    let layout = program.layout(&instance)?;
    let (mut offsets, mut errors) = (Vec::new(), Vec::new());
    for (field, offset) in declaration.fields {
        match field.find(&layout, program) {
            Ok(actual) => offsets.push((actual, *offset)),
            Err(error) => errors.push(error),
        }
    }
    let declared = declaration.fields.iter().map(|(field, _)| field.name);
    let names: Vec<_> = layout.fields.iter().map(|field| &*field.name).collect();
    if !errors.is_empty() {
        return Ok(errors);
    }
    if !declared.eq(names.iter().copied()) {
        errors.push(LayoutError::Fields(names.join(", ")));
    } else if offsets.iter().any(|(cs, rust)| cs != rust) {
        errors.push(LayoutError::Places);
    } else if declaration.size != layout.size {
        // Where .NET chooses the layout, it rounds the size of larger structs up.
        errors.push(if declaration.size.next_multiple_of(8) == layout.size {
            LayoutError::Size(layout.size, declaration.size)
        } else {
            LayoutError::Places
        });
    }
    Ok(errors)
}

/// Stores where the program has the fields of a view, and returns what is wrong with them.
fn locate(view: &View, program: &Program) -> Result<Vec<LayoutError>, LayoutError> {
    let instance = program.find_instance(view.class)?;
    let class = instance.class;
    if class.is_interface().map_err(metadata::Error::from)? {
        return Err(LayoutError::Interface);
    }
    let is_struct = class.is_struct().map_err(metadata::Error::from)?;
    if !is_struct && view.class.contains('`') {
        return Err(LayoutError::Generic);
    }
    if is_open(view.class) {
        return Err(ClassError::NoTypes(view.class.to_owned()).into());
    }
    let layout = program.layout(&instance)?;
    let id = if is_struct { 0 } else { layout.id };
    view.id.store(id, Ordering::Relaxed);
    let mut errors = Vec::new();
    for (field, place) in view.fields {
        match field.find(&layout, program) {
            Ok(offset) => place.store(offset, Ordering::Relaxed),
            Err(error) => errors.push(error),
        }
    }
    Ok(errors)
}
