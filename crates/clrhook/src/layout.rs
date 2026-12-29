//! Compares structs that a library declares with those of the program.

use std::ptr;

use thiserror::Error;

use crate::metadata::{self, ClassError, CsType, Program};
use crate::types::Value;

/// A struct of the program, as a library declares it.
#[derive(Debug)]
pub struct Declaration {
    /// The full name in C#.
    pub class: &'static str,
    /// The size in Rust.
    pub size: usize,
    /// All fields.
    pub fields: &'static [Field],
}

/// A field, as a library declares it.
#[derive(Debug)]
pub struct Field {
    /// The name in C#, where a property counts as a field.
    name: &'static str,
    offset: usize,
    /// The type as the library writes it.
    rust_type: &'static str,
    fits: fn(CsType<'_>) -> bool,
    prepare: fn(&mut Layouts<'_>),
}

impl Field {
    /// Describes a field of type `T`, which the library writes as `rust_type`.
    #[must_use]
    pub const fn new<T: Value>(name: &'static str, offset: usize, rust_type: &'static str) -> Self {
        Self {
            name,
            offset,
            rust_type,
            fits: T::fits,
            prepare: T::prepare,
        }
    }
}

/// The reasons why a declaration is wrong.
#[derive(Debug, Error)]
enum LayoutError {
    #[error("there is no field {0}")]
    NoField(&'static str),
    #[error("the field {name} is of the type {cs_type}, not {rust_type}")]
    FieldType {
        name: &'static str,
        cs_type: String,
        rust_type: &'static str,
    },
    #[error("all fields have to be declared in this order: {0}")]
    Fields(String),
    #[error("the struct has a layout that Rust can't repeat")]
    Places,
    #[error("it is no struct")]
    NoStruct,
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
    checked: Vec<*const Declaration>,
    pub(crate) problems: Vec<String>,
}

impl<'a> Layouts<'a> {
    pub(crate) fn new(program: &'a Program) -> Self {
        Self {
            program,
            checked: Vec::new(),
            problems: Vec::new(),
        }
    }

    /// Checks a struct and all structs inside of it, unless that has already happened.
    pub fn check(&mut self, declaration: &'static Declaration) {
        if self.checked.contains(&ptr::from_ref(declaration)) {
            return;
        }
        self.checked.push(declaration);
        let mut add = |error| {
            let problem = format!("{}: {error}", declaration.class);
            self.problems.push(problem);
        };
        match compare(declaration, self.program) {
            Ok(errors) => errors.into_iter().for_each(add),
            Err(error) => add(error),
        }
        for field in declaration.fields {
            (field.prepare)(self);
        }
    }
}

/// Returns every difference between a struct and its declaration.
fn compare(declaration: &Declaration, program: &Program) -> Result<Vec<LayoutError>, LayoutError> {
    let class = program.find(declaration.class)?;
    if !class.is_struct().map_err(metadata::Error::from)? {
        return Err(LayoutError::NoStruct);
    }
    let layout = class.layout(&program.runtime)?;
    let mut errors = Vec::new();
    for field in declaration.fields {
        match layout.fields.iter().find(|one| one.name == field.name) {
            None => errors.push(LayoutError::NoField(field.name)),
            Some(actual) => {
                let cs_type = CsType::new(program, class.module, &actual.signature);
                if !(field.fits)(cs_type) {
                    errors.push(LayoutError::FieldType {
                        name: field.name,
                        cs_type: class.module.describe(&actual.signature),
                        rust_type: field.rust_type,
                    });
                }
            }
        }
    }
    if !errors.is_empty() {
        return Ok(errors);
    }
    let names: Vec<_> = layout.fields.iter().map(|one| &*one.name).collect();
    if !declaration
        .fields
        .iter()
        .map(|one| one.name)
        .eq(names.iter().copied())
    {
        errors.push(LayoutError::Fields(names.join(", ")));
    } else if declaration.size != layout.size
        || !declaration
            .fields
            .iter()
            .map(|one| one.offset)
            .eq(layout.fields.iter().map(|one| one.offset))
    {
        errors.push(LayoutError::Places);
    }
    Ok(errors)
}
