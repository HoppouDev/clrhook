//! Finds classes and methods by name in the assemblies of the program.

use std::{ptr, slice};

use clr_profiler_il::{ErrorKind, Signature, TypeSignature};
use clr_profiler_sys::{
    COR_PRF_MODULE_FLAGS, CorMethodAttr, CorOpenFlags, HCORENUM, HRESULT, ICorProfilerInfo10,
    ICorProfilerModuleEnum, IMetaDataEmit, IMetaDataImport, IUnknown, Interface, ModuleID, Token,
    ULONG, WCHAR, mdMethodDef, mdToken, mdTypeDef,
};
use thiserror::Error;

use crate::runtime::{CallError, check, own};

/// The runtime allows no longer names, including the null at the end.
const MAX_NAME: usize = 1024;
/// The kinds of tokens that lead to a class, in this module and in another one.
const TYPE_DEF: u8 = 0x02;
const TYPE_REF: u8 = 0x01;

/// Metadata that can't be read.
#[derive(Debug, Error)]
pub(crate) enum Error {
    #[error(transparent)]
    Call(#[from] CallError),
    #[error("the metadata has a signature that makes no sense: {0}")]
    Signature(#[from] clr_profiler_il::Error),
}

/// The assemblies that the program has loaded.
pub(crate) struct Program {
    pub(crate) runtime: ICorProfilerInfo10,
    modules: Vec<Module>,
}

/// The code and metadata of an assembly.
pub(crate) struct Module {
    pub(crate) id: ModuleID,
    pub(crate) assembly: String,
    import: IMetaDataImport,
}

/// A class, struct, enum or interface.
#[derive(Clone, Copy)]
pub(crate) struct Class<'a> {
    pub(crate) module: &'a Module,
    token: mdTypeDef,
}

/// A method with the types of its parameters, where `this` comes first.
pub(crate) struct Method<'a> {
    pub(crate) module: &'a Module,
    pub(crate) token: mdMethodDef,
    pub(crate) parameters: Vec<TypeSignature>,
}

/// A C# type as a signature mentions it.
#[derive(Clone, Copy)]
#[expect(
    missing_debug_implementations,
    reason = "the runtime's interfaces have none"
)]
pub struct CsType<'a> {
    program: &'a Program,
    module: &'a Module,
    signature: &'a TypeSignature,
}

impl Program {
    pub(crate) fn open(runtime: ICorProfilerInfo10) -> Result<Self, CallError> {
        let mut list = ptr::null_mut();
        // SAFETY: The interface is alive, and `list` has room for the pointer.
        check("EnumModules", unsafe { runtime.EnumModules(&mut list) })?;
        // SAFETY: The call has handed over the list.
        let list: ICorProfilerModuleEnum = unsafe { own("EnumModules", list.cast()) }?;
        let mut modules = Vec::new();
        loop {
            let (mut id, mut count) = (0, 0);
            // SAFETY: There is room for one module and the count.
            check("Next", unsafe { list.Next(1, &mut id, &mut count) })?;
            if count == 0 {
                break;
            }
            modules.extend(Module::open(&runtime, id));
        }
        Ok(Self { runtime, modules })
    }

    /// Returns every class with a full name such as `MyApp.Player`, `MyApp.Player+Stats` or `MyApp!MyApp.Player`.
    pub(crate) fn find(&self, name: &str) -> Vec<Class<'_>> {
        let (assembly, class) = match name.split_once('!') {
            Some((assembly, class)) => (Some(assembly), class),
            None => (None, name),
        };
        self.modules
            .iter()
            .filter(|module| assembly.is_none_or(|assembly| module.assembly == assembly))
            .filter_map(|module| module.find(class))
            .collect()
    }
}

impl Module {
    /// Opens a module, or returns nothing if it is still being loaded or has no code that stays the same.
    fn open(runtime: &ICorProfilerInfo10, id: ModuleID) -> Option<Self> {
        let (mut assembly, mut flags) = (0, 0);
        // SAFETY: The module is from the runtime, and the call may leave out what isn't asked for.
        let result = unsafe {
            runtime.GetModuleInfo2(
                id,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut assembly,
                &mut flags,
            )
        };
        check("GetModuleInfo2", result).ok()?;
        let unusable = COR_PRF_MODULE_FLAGS::COR_PRF_MODULE_DYNAMIC
            | COR_PRF_MODULE_FLAGS::COR_PRF_MODULE_RESOURCE;
        if flags & unusable.bits() != 0 {
            return None;
        }
        let assembly = read_name("GetAssemblyInfo", |name, len| {
            // SAFETY: The buffer has this length, and the call may leave out the rest.
            unsafe {
                runtime.GetAssemblyInfo(
                    assembly,
                    len,
                    ptr::null_mut(),
                    name,
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            }
        });
        Some(Self {
            id,
            assembly: assembly.ok()?,
            import: open_metadata(runtime, id, CorOpenFlags::ofRead).ok()?,
        })
    }

    fn find(&self, name: &str) -> Option<Class<'_>> {
        let mut token = 0;
        for name in name.split('+') {
            let (name, outer) = (to_utf16(name), token);
            // SAFETY: The name ends with a null, and `token` has room for the class.
            let result = unsafe {
                self.import
                    .FindTypeDefByName(name.as_ptr(), outer, &mut token)
            };
            check("FindTypeDefByName", result).ok()?;
        }
        Some(Class {
            module: self,
            token,
        })
    }

    /// Returns the full name of a class, by which [`Program::find`] finds it.
    fn class_name(&self, token: Token) -> Result<String, CallError> {
        let mut outer = 0;
        let name = if token.table() == TYPE_DEF {
            // SAFETY: There is room for the outer class, without which the call fails.
            unsafe { self.import.GetNestedClassProps(token.as_raw(), &mut outer) };
            read_name("GetTypeDefProps", |name, len| {
                // SAFETY: The buffer has this length, and the call may leave out the rest.
                unsafe {
                    self.import.GetTypeDefProps(
                        token.as_raw(),
                        name,
                        len,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                    )
                }
            })
        } else {
            read_name("GetTypeRefProps", |name, len| {
                // SAFETY: The buffer has this length, and there is room for the outer class.
                unsafe {
                    self.import.GetTypeRefProps(
                        token.as_raw(),
                        &mut outer,
                        name,
                        len,
                        ptr::null_mut(),
                    )
                }
            })
        }?;
        let outer = Token::from_raw(outer);
        if outer.is_nil() || !matches!(outer.table(), TYPE_DEF | TYPE_REF) {
            return Ok(name);
        }
        Ok(format!("{}+{name}", self.class_name(outer)?))
    }

    /// Writes a type like C# does.
    pub(crate) fn describe(&self, signature: &TypeSignature) -> String {
        let name = |token| self.class_name(token).unwrap_or_else(|_| "?".to_owned());
        match signature {
            TypeSignature::Primitive(element) => keyword(*element).to_owned(),
            TypeSignature::Class { token, .. } => name(*token),
            TypeSignature::Pointer(target) => format!("{}*", self.describe(target)),
            TypeSignature::ByRef(target) => format!("ref {}", self.describe(target)),
            TypeSignature::Vector(element) => format!("{}[]", self.describe(element)),
            TypeSignature::Array { element, rank, .. } => {
                let commas = ",".repeat((*rank as usize).saturating_sub(1));
                format!("{}[{commas}]", self.describe(element))
            }
            TypeSignature::GenericParameter { .. } => "T".to_owned(),
            TypeSignature::GenericInstance {
                token, arguments, ..
            } => format!("{}<{}>", name(*token), self.describe_all(arguments)),
            TypeSignature::FunctionPointer(_) => "delegate*".to_owned(),
            TypeSignature::Modifier { element, .. } | TypeSignature::Pinned(element) => {
                self.describe(element)
            }
        }
    }

    pub(crate) fn describe_all(&self, signatures: &[TypeSignature]) -> String {
        let names: Vec<_> = signatures.iter().map(|one| self.describe(one)).collect();
        names.join(", ")
    }

    /// Returns a token for the signature of a call, which the module gets if it has none like it.
    pub(crate) fn signature_token(
        &self,
        runtime: &ICorProfilerInfo10,
        signature: &[u8],
    ) -> Result<Token, CallError> {
        let emit: IMetaDataEmit = open_metadata(runtime, self.id, CorOpenFlags::ofWrite)?;
        let (len, mut token) = (signature.len() as ULONG, 0);
        // SAFETY: The signature has this length, and there is room for the token.
        check("GetTokenFromSig", unsafe {
            emit.GetTokenFromSig(signature.as_ptr(), len, &mut token)
        })?;
        Ok(Token::from_raw(token))
    }
}

impl<'a> Class<'a> {
    /// Returns every overload of a method that the class doesn't inherit.
    pub(crate) fn methods(self, name: &str) -> Result<Vec<Method<'a>>, Error> {
        let (import, name) = (&self.module.import, to_utf16(name));
        let tokens = self.tokens("EnumMethodsWithName", |list, token, count| {
            // SAFETY: The name ends with a null, and there is room for one method and the count.
            unsafe { import.EnumMethodsWithName(list, self.token, name.as_ptr(), token, 1, count) }
        })?;
        tokens.into_iter().map(|token| self.method(token)).collect()
    }

    fn method(self, token: mdMethodDef) -> Result<Method<'a>, Error> {
        let (mut attributes, mut signature, mut len) = (0, ptr::null(), 0);
        // SAFETY: There is room for what is asked for, and the call may leave out the rest.
        check("GetMethodProps", unsafe {
            self.module.import.GetMethodProps(
                token,
                ptr::null_mut(),
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &mut attributes,
                &mut signature,
                &mut len,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        })?;
        // SAFETY: The call has returned a signature with its length, which lives as long as the module.
        let signature = unsafe { slice::from_raw_parts(signature, len as usize) };
        let Signature::Method(signature) = Signature::parse(signature)? else {
            return Err(clr_profiler_il::Error::from(ErrorKind::InvalidSignature).into());
        };
        let mut parameters = signature.parameters;
        if attributes & CorMethodAttr::mdStatic.bits() == 0 {
            parameters.insert(0, self.this()?);
        }
        Ok(Method {
            module: self.module,
            token,
            parameters,
        })
    }

    /// Returns the type of `this`, which is a reference to the value in the methods of a struct.
    fn this(self) -> Result<TypeSignature, CallError> {
        let value_type = matches!(
            self.base()?.as_deref(),
            Some("System.ValueType" | "System.Enum")
        );
        let this = TypeSignature::Class {
            value_type,
            token: Token::from_raw(self.token),
        };
        Ok(if value_type {
            TypeSignature::ByRef(this.into())
        } else {
            this
        })
    }

    /// Returns the full name of the base class, unless there is none or it is generic.
    fn base(self) -> Result<Option<String>, CallError> {
        let mut base = 0;
        // SAFETY: There is room for the base class, and the call may leave out the rest.
        check("GetTypeDefProps", unsafe {
            self.module.import.GetTypeDefProps(
                self.token,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut base,
            )
        })?;
        let base = Token::from_raw(base);
        if base.is_nil() || !matches!(base.table(), TYPE_DEF | TYPE_REF) {
            return Ok(None);
        }
        self.module.class_name(base).map(Some)
    }

    /// Returns the C# keyword for the numbers of an enum, or nothing for any other class.
    fn enum_keyword(self) -> Option<&'static str> {
        if self.base().ok()?? != "System.Enum" {
            return None;
        }
        match self.field("value__").ok()?? {
            TypeSignature::Primitive(element) => Some(keyword(element)),
            _ => None,
        }
    }

    /// Returns the type of a field that the class doesn't inherit.
    fn field(self, name: &str) -> Result<Option<TypeSignature>, Error> {
        let (import, name) = (&self.module.import, to_utf16(name));
        let tokens = self.tokens("EnumFieldsWithName", |list, token, count| {
            // SAFETY: The name ends with a null, and there is room for one field and the count.
            unsafe { import.EnumFieldsWithName(list, self.token, name.as_ptr(), token, 1, count) }
        })?;
        let Some(&token) = tokens.first() else {
            return Ok(None);
        };
        let (mut signature, mut len) = (ptr::null(), 0);
        // SAFETY: There is room for what is asked for, and the call may leave out the rest.
        check("GetFieldProps", unsafe {
            import.GetFieldProps(
                token,
                ptr::null_mut(),
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut signature,
                &mut len,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        })?;
        // SAFETY: The call has returned a signature with its length, which lives as long as the module.
        let signature = unsafe { slice::from_raw_parts(signature, len as usize) };
        match Signature::parse(signature)? {
            Signature::Field(field) => Ok(Some(field)),
            _ => Ok(None),
        }
    }

    /// Collects the tokens that `next` puts into its second argument, until it counts none.
    fn tokens(
        self,
        call: &'static str,
        mut next: impl FnMut(&mut HCORENUM, &mut mdToken, &mut ULONG) -> HRESULT,
    ) -> Result<Vec<mdToken>, CallError> {
        let (mut list, mut tokens) = (ptr::null(), Vec::new());
        let result = loop {
            let (mut token, mut count) = (0, 0);
            let result = check(call, next(&mut list, &mut token, &mut count));
            if result.is_err() || count == 0 {
                break result;
            }
            tokens.push(token);
        };
        // SAFETY: The list is from the same metadata and isn't used any more.
        unsafe { self.module.import.CloseEnum(list) };
        result.map(|()| tokens)
    }
}

impl<'a> Method<'a> {
    /// Returns the code as the compiler made it, whatever a hook has added since.
    pub(crate) fn code(&self, runtime: &ICorProfilerInfo10) -> Result<&'a [u8], CallError> {
        let (mut code, mut len) = (ptr::null(), 0);
        // SAFETY: The method is from the runtime, and there is room for both results.
        check("GetILFunctionBody", unsafe {
            runtime.GetILFunctionBody(self.module.id, self.token, &mut code, &mut len)
        })?;
        // SAFETY: The call has returned the code with its length, which lives as long as the module.
        Ok(unsafe { slice::from_raw_parts(code, len as usize) })
    }
}

impl<'a> CsType<'a> {
    pub(crate) fn new(
        program: &'a Program,
        module: &'a Module,
        mut signature: &'a TypeSignature,
    ) -> Self {
        // Modifiers such as that of `in` only matter to compilers.
        while let TypeSignature::Modifier { element, .. } = signature {
            signature = element;
        }
        Self {
            program,
            module,
            signature,
        }
    }

    /// Returns the C# keyword for a built-in type, for the numbers of an enum or for a pointer.
    pub(crate) fn keyword(self) -> Option<&'static str> {
        match self.signature {
            TypeSignature::Primitive(element) => Some(keyword(*element)),
            TypeSignature::Class { token, .. } => self.resolve(*token)?.enum_keyword(),
            TypeSignature::Pointer(_) | TypeSignature::FunctionPointer(_) => Some("nuint"),
            _ => None,
        }
    }

    /// Returns whether it is a class, interface, array or anything else that is an object.
    pub(crate) fn is_object(self) -> bool {
        match self.signature {
            TypeSignature::Primitive(element) => matches!(keyword(*element), "string" | "object"),
            TypeSignature::Class { value_type, .. }
            | TypeSignature::GenericInstance { value_type, .. } => !value_type,
            TypeSignature::Vector(_) | TypeSignature::Array { .. } => true,
            _ => false,
        }
    }

    /// Finds the class behind a token, unless several assemblies have one with this name.
    fn resolve(self, token: Token) -> Option<Class<'a>> {
        if token.table() == TYPE_DEF {
            return Some(Class {
                module: self.module,
                token: token.as_raw(),
            });
        }
        let name = self.module.class_name(token).ok()?;
        match self.program.find(&name)[..] {
            [class] => Some(class),
            _ => None,
        }
    }
}

/// Opens the metadata of a module, for writing if the flags say so.
fn open_metadata<I: Interface>(
    runtime: &ICorProfilerInfo10,
    module: ModuleID,
    flags: CorOpenFlags,
) -> Result<I, CallError> {
    let mut metadata = ptr::null_mut::<IUnknown>();
    // SAFETY: The module is from the runtime, and `metadata` has room for the pointer.
    check("GetModuleMetaData", unsafe {
        runtime.GetModuleMetaData(module, flags.bits(), &I::IID, &mut metadata)
    })?;
    // SAFETY: The call has handed over the object.
    unsafe { own("GetModuleMetaData", metadata) }
}

/// Returns the name that `read` writes into a buffer of the given length.
fn read_name(
    call: &'static str,
    read: impl FnOnce(*mut WCHAR, ULONG) -> HRESULT,
) -> Result<String, CallError> {
    let mut name = [0; MAX_NAME];
    check(call, read(name.as_mut_ptr(), MAX_NAME as ULONG))?;
    let len = name.iter().position(|&unit| unit == 0).unwrap_or(MAX_NAME);
    Ok(String::from_utf16_lossy(&name[..len]))
}

/// Returns a name with a null at its end, as the runtime wants it.
fn to_utf16(name: &str) -> Vec<WCHAR> {
    name.encode_utf16().chain([0]).collect()
}

/// Returns the C# keyword for an element type of ECMA-335.
fn keyword(element: u8) -> &'static str {
    match element {
        0x01 => "void",
        0x02 => "bool",
        0x03 => "char",
        0x04 => "sbyte",
        0x05 => "byte",
        0x06 => "short",
        0x07 => "ushort",
        0x08 => "int",
        0x09 => "uint",
        0x0a => "long",
        0x0b => "ulong",
        0x0c => "float",
        0x0d => "double",
        0x0e => "string",
        0x18 => "nint",
        0x19 => "nuint",
        0x1c => "object",
        _ => "?",
    }
}
