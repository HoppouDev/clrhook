//! Finds classes and methods by name in the assemblies of the program.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::{iter, ptr, slice};

use clr_profiler_il::{
    ErrorKind, Signature, TypeSignature, compress_data, compress_token, uncompress_data,
};
use clr_profiler_sys::{
    COR_FIELD_OFFSET, COR_PRF_MODULE_FLAGS, ClassID, CorCallingConvention, CorElementType,
    CorMethodAttr, CorOpenFlags, CorTypeAttr, HCORENUM, HRESULT, ICorProfilerInfo10,
    ICorProfilerModuleEnum, IMetaDataAssemblyEmit, IMetaDataAssemblyImport, IMetaDataEmit,
    IMetaDataEmit2, IMetaDataImport, IMetaDataImport2, IUnknown, Interface, ModuleID, Token, ULONG,
    WCHAR, mdFieldDef, mdMethodDef, mdToken, mdTypeDef,
};
use thiserror::Error;

use crate::object::base_class;
use crate::runtime::{CallError, check, own, query};

/// The runtime allows no longer names, including the null at the end.
const MAX_NAME: usize = 1024;
/// The kinds of tokens that lead to a class: one in this module, one in another and a generic one with its types.
const TYPE_DEF: u8 = 0x02;
const TYPE_REF: u8 = 0x01;
const TYPE_SPEC: u8 = 0x1b;
/// The kind of tokens for the assemblies that a module refers to.
const ASSEMBLY_REF: u8 = 0x23;
/// The assembly with the classes that the runtime itself needs.
const CORE_LIBRARY: &str = "System.Private.CoreLib";
/// The most assemblies that can refer to one another for a class, which only ends a circle of them.
const MAX_FORWARDS: usize = 8;
/// The kind of tokens for methods of other modules and of generic classes with their types.
const MEMBER_REF: u8 = 0x0a;
/// The flag of the methods that .NET 11 calls runtime-async.
const RUNTIME_ASYNC: u32 = 0x2000;
/// The flag of a type parameter that says `allows ref struct`.
const ALLOWS_REF_STRUCT: u32 = 0x20;

/// The attributes by which the compiler marks an `in` and a `ref readonly`, the first of them also what is `readonly`.
const READ_ONLY: [&str; 2] = [
    "System.Runtime.CompilerServices.IsReadOnlyAttribute",
    "System.Runtime.CompilerServices.RequiresLocationAttribute",
];

/// The built-in types by their number in ECMA-335, with their C# keywords and their classes.
const KEYWORDS: [(u8, &str, &str); 17] = [
    (0x01, "void", "System.Void"),
    (0x02, "bool", "System.Boolean"),
    (0x03, "char", "System.Char"),
    (0x04, "sbyte", "System.SByte"),
    (0x05, "byte", "System.Byte"),
    (0x06, "short", "System.Int16"),
    (0x07, "ushort", "System.UInt16"),
    (0x08, "int", "System.Int32"),
    (0x09, "uint", "System.UInt32"),
    (0x0a, "long", "System.Int64"),
    (0x0b, "ulong", "System.UInt64"),
    (0x0c, "float", "System.Single"),
    (0x0d, "double", "System.Double"),
    (0x0e, "string", "System.String"),
    (0x18, "nint", "System.IntPtr"),
    (0x19, "nuint", "System.UIntPtr"),
    (0x1c, "object", "System.Object"),
];

/// Metadata that can't be read.
#[derive(Debug, Error)]
pub(crate) enum Error {
    #[error(transparent)]
    Call(#[from] CallError),
    #[error("the metadata has a signature that makes no sense: {0}")]
    Signature(#[from] clr_profiler_il::Error),
    #[error("clrhook doesn't know how this version of .NET keeps classes")]
    Classes,
    #[error("the method has no access to the class {0}, so hooks can't put anything there")]
    Hidden(String),
    #[error("there is no class for the type {0}, or several assemblies have one")]
    Unknown(String),
    #[error(transparent)]
    Class(#[from] ClassError),
}

/// The reasons why a name doesn't lead to one class.
#[derive(Debug, Error)]
pub(crate) enum ClassError {
    #[error("the program has loaded no assembly with the class {0}")]
    None(String),
    #[error("several assemblies have the class, so put one of them and `!` in front of it: {0}")]
    Several(String),
    #[error("{0} is generic, so add its types, as in `{0}<int>`")]
    NoTypes(String),
    #[error("the metadata of the class can't be read: {0}")]
    Metadata(#[from] CallError),
}

/// The assemblies that the program has loaded.
pub(crate) struct Program {
    pub(crate) runtime: ICorProfilerInfo10,
    modules: Vec<Module>,
    /// The methods that modules have got.
    added: RefCell<BTreeMap<(ModuleID, Purpose), Token>>,
    /// Whether all hooks are right, so that modules can get methods.
    pub(crate) is_checked: Cell<bool>,
}

/// What a method is added for: the address of a delegate and 0, or the token of a method and a number.
pub(crate) type Purpose = (usize, usize);

/// The code and metadata of an assembly.
pub(crate) struct Module {
    pub(crate) id: ModuleID,
    pub(crate) assembly: String,
    import: IMetaDataImport,
}

/// A class, struct, enum or interface.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Class<'a> {
    pub(crate) module: &'a Module,
    token: mdTypeDef,
}

/// A class with the types that a name has given it, which only a generic one needs.
#[derive(Clone)]
pub(crate) struct Instance<'a> {
    pub(crate) class: Class<'a>,
    arguments: Vec<Argument<'a>>,
}

/// A type that a generic class has been given.
#[derive(Clone)]
pub(crate) struct Argument<'a> {
    /// The module whose tokens the signature uses.
    module: &'a Module,
    signature: TypeSignature,
    /// What each `T` in the signature stands for.
    types: Vec<Argument<'a>>,
}

/// A method with the types of its parameters, where `this` comes first, and of its result.
pub(crate) struct Method<'a> {
    pub(crate) class: Class<'a>,
    pub(crate) token: mdMethodDef,
    name: String,
    pub(crate) parameters: Vec<TypeSignature>,
    pub(crate) result: TypeSignature,
    /// The bytes of the result's type in the signature, without modifiers.
    pub(crate) result_signature: Vec<u8>,
    /// Whether the result and then each parameter is a `ref` that nothing may write to.
    pub(crate) read_only: Vec<bool>,
    attributes: u32,
    /// Whether the code returns what is in the task that the method returns.
    pub(crate) is_runtime_async: bool,
}

/// A method of a generic class with its types, as code mentions it.
pub(crate) struct Member<'a> {
    pub(crate) name: String,
    pub(crate) signature: &'a [u8],
    pub(crate) class_type: Option<TypeSignature>,
    /// The bytes of the class with its types.
    pub(crate) class_signature: &'a [u8],
}

/// How the objects of a class look in memory, or a struct.
pub(crate) struct Layout<'a> {
    pub(crate) id: ClassID,
    pub(crate) size: usize,
    /// All fields that aren't static by their places, with those of base classes behind.
    pub(crate) fields: Vec<Field<'a>>,
}

/// A field, where a property counts as one of the same name.
pub(crate) struct Field<'a> {
    pub(crate) module: &'a Module,
    pub(crate) name: String,
    pub(crate) signature: TypeSignature,
    pub(crate) offset: usize,
    /// What each `T` in the signature stands for.
    types: Vec<Argument<'a>>,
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
    /// What each `T` of a class in the signature stands for, as far as that is known.
    types: &'a [Argument<'a>],
    /// Whether it is a `ref` that nothing may write to.
    is_read_only: bool,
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
        Ok(Self {
            runtime,
            modules,
            added: RefCell::default(),
            is_checked: Cell::new(false),
        })
    }

    /// Adds a static method with a class of its own to a module, unless that already has the one with this key.
    ///
    /// The token leads nowhere as long as the hooks aren't checked, so that a failed attach leaves nothing behind.
    pub(crate) fn add_method(
        &self,
        module: &Module,
        key: Purpose,
        signature: &[u8],
        code: &[u8],
    ) -> Result<Token, Error> {
        if !self.is_checked.get() {
            return Ok(Token::from_raw(0));
        }
        let mut added = self.added.borrow_mut();
        if let Some(token) = added.get(&(module.id, key)) {
            return Ok(*token);
        }
        let base = self
            .find_core("System.Object")?
            .token_for(module.global(), self)?;
        // C# can't have such a name, so no other class does.
        let name = to_utf16(&format!("<clrhook>{}", added.len()));
        let kind = CorTypeAttr::tdNotPublic | CorTypeAttr::tdAbstract | CorTypeAttr::tdSealed;
        let emit: IMetaDataEmit = open_metadata(&self.runtime, module.id, CorOpenFlags::ofWrite)?;
        let (mut class, mut method) = (0, 0);
        // SAFETY: The name ends with a null, no interfaces need no list, and there is room for the token.
        check("DefineTypeDef", unsafe {
            let base = base.as_raw();
            emit.DefineTypeDef(name.as_ptr(), kind.bits(), base, ptr::null(), &mut class)
        })?;
        let (name, len) = (to_utf16("Invoke"), signature.len() as ULONG);
        let kind = CorMethodAttr::mdAssem | CorMethodAttr::mdStatic | CorMethodAttr::mdHideBySig;
        // SAFETY: The name ends with a null, the signature has this length, and there is room for the token.
        check("DefineMethod", unsafe {
            let signature = signature.as_ptr();
            emit.DefineMethod(
                class,
                name.as_ptr(),
                kind.bits(),
                signature,
                len,
                0,
                0,
                &mut method,
            )
        })?;
        // Code has to start at a multiple of 4 bytes, and the runtime uses it as long as the program runs.
        let mut words = vec![0_u32; code.len().div_ceil(4)];
        for (word, bytes) in words.iter_mut().zip(code.chunks(4)) {
            let mut all = [0; 4];
            all[..bytes.len()].copy_from_slice(bytes);
            *word = u32::from_ne_bytes(all);
        }
        let code = Vec::leak(words).as_ptr();
        // SAFETY: The method is new, and its code stays there.
        check("SetILFunctionBody", unsafe {
            self.runtime
                .SetILFunctionBody(module.id, method, code.cast())
        })?;
        // SAFETY: The module is from the runtime, and nothing else changes its metadata meanwhile.
        check("ApplyMetaData", unsafe {
            self.runtime.ApplyMetaData(module.id)
        })?;
        let token = Token::from_raw(method);
        added.insert((module.id, key), token);
        Ok(token)
    }

    /// Finds the class with a full name such as `MyApp.Player`, `MyApp.Player+Stats` or `MyApp!MyApp.Player`.
    pub(crate) fn find(&self, name: &str) -> Result<Class<'_>, ClassError> {
        match self.find_all(name)[..] {
            [] => Err(ClassError::None(name.to_owned())),
            [class] => Ok(class),
            ref classes => {
                let names: Vec<_> = classes.iter().map(|one| &*one.module.assembly).collect();
                Err(ClassError::Several(names.join(", ")))
            }
        }
    }

    /// Finds a class of the runtime, whatever other assemblies call theirs.
    pub(crate) fn find_core(&self, name: &str) -> Result<Class<'_>, ClassError> {
        self.find(&format!("{CORE_LIBRARY}!{name}"))
    }

    /// Finds the same class together with its types, as in ``System.ValueTuple`2<int, MyApp.Color[]>``.
    pub(crate) fn find_instance(&self, name: &str) -> Result<Instance<'_>, ClassError> {
        let (class, arguments) = split_arguments(name);
        let arguments = arguments.into_iter().map(|name| self.find_argument(name));
        Ok(Instance {
            class: self.find(class)?,
            arguments: arguments.collect::<Result<_, _>>()?,
        })
    }

    /// Finds a type by its name, which can also be a keyword or that of an array.
    pub(crate) fn find_argument(&self, name: &str) -> Result<Argument<'_>, ClassError> {
        if let Some(element) = name.strip_suffix("[]") {
            let element = self.find_argument(element)?;
            return Ok(Argument {
                signature: TypeSignature::Vector(element.signature.into()),
                ..element
            });
        }
        if let Some((element, _, class)) = KEYWORDS
            .iter()
            .find(|(_, one, class)| [*one, *class].contains(&name))
        {
            return Ok(Argument {
                module: self.find_core(class)?.module,
                signature: TypeSignature::Primitive(*element),
                types: Vec::new(),
            });
        }
        if is_open(name) {
            return Err(ClassError::NoTypes(name.to_owned()));
        }
        Ok(self.argument(self.find_instance(name)?)?)
    }

    /// Returns a generic class with these types.
    pub(crate) fn generic<'a>(
        &'a self,
        name: &str,
        arguments: Vec<Argument<'a>>,
    ) -> Result<Argument<'a>, ClassError> {
        let class = self.find(name)?;
        Ok(self.argument(Instance { class, arguments })?)
    }

    fn argument<'a>(&self, instance: Instance<'a>) -> Result<Argument<'a>, CallError> {
        let Instance { class, arguments } = instance;
        let (value_type, token) = (class.is_struct()?, Token::from_raw(class.token));
        let signature = if arguments.is_empty() {
            TypeSignature::Class { value_type, token }
        } else {
            // The types can be from other modules, whose tokens this signature can't use.
            TypeSignature::GenericInstance {
                value_type,
                token,
                arguments: own_types(arguments.len() as u32),
            }
        };
        Ok(Argument {
            module: class.module,
            signature,
            types: arguments,
        })
    }

    fn find_all(&self, name: &str) -> Vec<Class<'_>> {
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

    /// Finds the class behind a token, unless the program has loaded its assembly several times.
    fn resolve<'a>(&'a self, module: &'a Module, token: Token) -> Option<Class<'a>> {
        if token.is_nil() {
            return None;
        }
        match token.table() {
            TYPE_DEF => Some(Class {
                module,
                token: token.as_raw(),
            }),
            TYPE_SPEC => self.resolve(module, module.generic_class(token)?),
            _ => {
                let name = module.class_name(token).ok()?;
                match module.assembly_of(token)? {
                    Some(assembly) => self.find_in(assembly, &name),
                    None => module.find(&name),
                }
            }
        }
    }

    /// Finds a class in an assembly, or in the one to which that says it has moved.
    fn find_in(&self, mut assembly: String, name: &str) -> Option<Class<'_>> {
        for _ in 0..MAX_FORWARDS {
            let mut modules = self.modules.iter().filter(|one| one.assembly == assembly);
            let Some(module) = modules.next() else {
                // Many assemblies only say that their classes have moved there, which the program needs no more.
                return self.find_core(name).ok();
            };
            if modules.next().is_some() {
                return None;
            }
            if let Some(class) = module.find(name) {
                return Some(class);
            }
            assembly = module.forward(name)?;
        }
        None
    }

    /// Returns the base class with its types, unless there is none or it can't be found.
    fn base<'a>(&'a self, instance: &Instance<'a>) -> Option<Instance<'a>> {
        let module = instance.class.module;
        let (_, token) = instance.class.props().ok()?;
        let arguments = if token.table() == TYPE_SPEC {
            let signature = parse_type(module.type_signature(token)?).ok()?;
            let TypeSignature::GenericInstance { arguments, .. } = signature else {
                return None;
            };
            let types = &instance.arguments;
            let arguments = arguments.into_iter();
            arguments
                .map(|one| Argument::with_types(module, one, types))
                .collect()
        } else {
            Vec::new()
        };
        Some(Instance {
            class: self.resolve(module, token)?,
            arguments,
        })
    }

    /// Returns whether a class is another one or inherits from it.
    fn inherits<'a>(&'a self, class: Class<'a>, other: Class<'a>) -> bool {
        iter::successors(Some(class), |class| {
            self.resolve(class.module, class.props().ok()?.1)
        })
        .any(|class| class == other)
    }

    /// Returns where a struct from the runtime has a field.
    pub(crate) fn place(&self, class: ClassID, name: &str) -> Result<usize, Error> {
        let module = self.find_core("System.Object")?.module;
        for field in offsets(&self.runtime, class)?.1 {
            let field = module.field(&field)?;
            if field.name == name {
                return Ok(field.offset);
            }
        }
        Err(Error::Classes)
    }

    /// Returns how the objects of a class look in memory, for which the program loads it.
    ///
    /// Only threads after [`enter`](crate::runtime::enter) may load one, or else the program crashes.
    pub(crate) fn layout<'a>(&'a self, instance: &Instance<'a>) -> Result<Layout<'a>, Error> {
        let first = instance.load(self)?;
        let mut layout = Layout {
            id: first,
            size: offsets(&self.runtime, first)?.0,
            fields: Vec::new(),
        };
        let mut id = first;
        let mut known = Some(instance.clone());
        while id != 0 {
            let (mut module, mut base) = (0, 0);
            // SAFETY: The class is from the runtime, and the call may leave out what isn't asked for.
            check("GetClassIDInfo2", unsafe {
                self.runtime.GetClassIDInfo2(
                    id,
                    &mut module,
                    ptr::null_mut(),
                    &mut base,
                    0,
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            })?;
            // SAFETY: The runtime has loaded the class.
            if unsafe { base_class(id) } != base {
                return Err(Error::Classes);
            }
            // A class that code has made while the program runs has no names to find.
            if let Some(module) = self.modules.iter().find(|one| one.id == module) {
                for field in offsets(&self.runtime, id)?.1 {
                    let mut field = module.field(&field)?;
                    if let Some(known) = &known {
                        field.types.clone_from(&known.arguments);
                    }
                    layout.fields.push(field);
                }
            }
            id = base;
            known = known.and_then(|one| self.base(&one));
        }
        Ok(layout)
    }
}

impl<'a> Argument<'a> {
    pub(crate) fn new(module: &'a Module, signature: TypeSignature) -> Self {
        Self {
            module,
            signature,
            types: Vec::new(),
        }
    }

    /// Returns a type of a signature in which each `T` stands for one of the given types.
    fn with_types(module: &'a Module, signature: TypeSignature, types: &[Self]) -> Self {
        match signature {
            TypeSignature::Modifier { element, .. } => Self::with_types(module, *element, types),
            TypeSignature::GenericParameter {
                method: false,
                index,
            } if let Some(argument) = types.get(index as usize) => argument.clone(),
            _ => Self {
                module,
                signature,
                types: types.to_vec(),
            },
        }
    }

    pub(crate) fn cs_type<'b>(&'b self, program: &'b Program) -> CsType<'b> {
        CsType::with_types(program, self.module, &self.signature, &self.types)
    }

    /// Returns a type that a method of this class mentions.
    pub(crate) fn parameter<'b>(
        &'b self,
        program: &'b Program,
        signature: &'b TypeSignature,
    ) -> CsType<'b> {
        CsType::with_types(program, self.module, signature, &self.types)
    }
}

impl Module {
    /// Returns the class for everything outside of a class, which every module has.
    pub(crate) fn global(&self) -> Class<'_> {
        Class {
            module: self,
            token: 0x0200_0001,
        }
    }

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

    pub(crate) fn find(&self, name: &str) -> Option<Class<'_>> {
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

    /// Returns the name of the assembly that a class of another module is from, or `None` for one of this module.
    #[expect(
        clippy::option_option,
        reason = "metadata that can't be read is no answer"
    )]
    fn assembly_of(&self, mut token: Token) -> Option<Option<String>> {
        while token.table() == TYPE_REF {
            let mut outer = 0;
            // SAFETY: There is room for the outer class or assembly, and the call may leave out the rest.
            let result = unsafe {
                self.import.GetTypeRefProps(
                    token.as_raw(),
                    &mut outer,
                    ptr::null_mut(),
                    0,
                    ptr::null_mut(),
                )
            };
            check("GetTypeRefProps", result).ok()?;
            token = Token::from_raw(outer);
        }
        if token.table() != ASSEMBLY_REF {
            return Some(None);
        }
        self.assembly_name(token).map(Some)
    }

    /// Returns the name of an assembly that the module refers to.
    fn assembly_name(&self, token: Token) -> Option<String> {
        let import: IMetaDataAssemblyImport = query("QueryInterface", &self.import).ok()?;
        let name = read_name("GetAssemblyRefProps", |name, len| {
            // SAFETY: The buffer has this length, and the call may leave out the rest.
            unsafe {
                import.GetAssemblyRefProps(
                    token.as_raw(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    name,
                    len,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            }
        });
        name.ok()
    }

    /// Returns the name of the assembly to which a class has moved, together with those inside of it.
    fn forward(&self, name: &str) -> Option<String> {
        let import: IMetaDataAssemblyImport = query("QueryInterface", &self.import).ok()?;
        let name = to_utf16(name.split('+').next()?);
        let (mut class, mut target) = (0, 0);
        // SAFETY: The name ends with a null, and there is room for the class.
        let result = unsafe { import.FindExportedTypeByName(name.as_ptr(), 0, &mut class) };
        check("FindExportedTypeByName", result).ok()?;
        // SAFETY: There is room for the assembly, and the call may leave out the rest.
        let result = unsafe {
            import.GetExportedTypeProps(
                class,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &mut target,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        check("GetExportedTypeProps", result).ok()?;
        let target = Token::from_raw(target);
        let is_moved = target.table() == ASSEMBLY_REF;
        is_moved.then(|| self.assembly_name(target))?
    }

    /// Returns the class behind a token for a generic one with its types.
    fn generic_class(&self, token: Token) -> Option<Token> {
        match parse_type(self.type_signature(token)?).ok()? {
            TypeSignature::GenericInstance { token, .. } => Some(token),
            _ => None,
        }
    }

    /// Returns the method of a generic class behind a token that code uses to call it.
    pub(crate) fn member(&self, token: Token) -> Option<Member<'_>> {
        if token.table() != MEMBER_REF {
            return None;
        }
        let (mut class, mut signature, mut len) = (0, ptr::null(), 0);
        let name = read_name("GetMemberRefProps", |name, name_len| {
            // SAFETY: The buffer has this length, and there is room for the rest.
            unsafe {
                self.import.GetMemberRefProps(
                    token.as_raw(),
                    &mut class,
                    name,
                    name_len,
                    ptr::null_mut(),
                    &mut signature,
                    &mut len,
                )
            }
        });
        let name = name.ok()?;
        let class = Token::from_raw(class);
        if class.table() != TYPE_SPEC {
            return None;
        }
        let class_signature = self.type_signature(class)?;
        Some(Member {
            name,
            class_type: parse_type(class_signature).ok(),
            class_signature,
            // SAFETY: The call has returned a signature with its length, which lives as long as the module.
            signature: unsafe { slice::from_raw_parts(signature, len as usize) },
        })
    }

    /// Returns the text that an attribute of a method starts with.
    pub(crate) fn attribute_text(&self, method: mdMethodDef, name: &str) -> Option<String> {
        parse_attribute_text(self.attribute(method, name)?)
    }

    /// Returns whether a parameter is an `in` or a `ref readonly`, where the result has the number 0.
    fn is_read_only(&self, method: mdMethodDef, number: usize) -> bool {
        let mut parameter = 0;
        // SAFETY: There is room for the parameter, without which the call fails.
        let result = unsafe {
            self.import
                .GetParamForMethodIndex(method, number as ULONG, &mut parameter)
        };
        check("GetParamForMethodIndex", result).is_ok()
            && READ_ONLY
                .iter()
                .any(|name| self.attribute(parameter, name).is_some())
    }

    /// Returns the data of an attribute.
    fn attribute(&self, owner: mdToken, name: &str) -> Option<&[u8]> {
        let (name, mut data, mut len) = (to_utf16(name), ptr::null_mut(), 0);
        // SAFETY: The name ends with a null, and there is room for the data and its length.
        let result = unsafe {
            self.import
                .GetCustomAttributeByName(owner, name.as_ptr(), &mut data, &mut len)
        };
        // Without the attribute, the call succeeds and leaves everything as it is.
        if check("GetCustomAttributeByName", result).is_err() || data.is_null() {
            return None;
        }
        // SAFETY: The call has returned the data with its length, which lives as long as the module.
        Some(unsafe { slice::from_raw_parts(data.cast::<u8>(), len as usize) })
    }

    /// Returns the bytes of the type behind a token.
    fn type_signature(&self, token: Token) -> Option<&[u8]> {
        let (mut signature, mut len) = (ptr::null(), 0);
        // SAFETY: There is room for the signature and its length.
        let result = unsafe {
            self.import
                .GetTypeSpecFromToken(token.as_raw(), &mut signature, &mut len)
        };
        check("GetTypeSpecFromToken", result).ok()?;
        // SAFETY: The call has returned a signature with its length, which lives as long as the module.
        Some(unsafe { slice::from_raw_parts(signature, len as usize) })
    }

    /// Describes a field, where the hidden one behind a property has its name.
    fn field(&self, field: &COR_FIELD_OFFSET) -> Result<Field<'_>, Error> {
        let (name, signature) = self.field_props(field.ridOfField)?;
        let property = name
            .strip_prefix('<')
            .and_then(|name| name.strip_suffix(">k__BackingField"));
        Ok(Field {
            module: self,
            name: property.unwrap_or(&name).to_owned(),
            signature,
            offset: field.ulOffset as usize,
            types: Vec::new(),
        })
    }

    fn field_props(&self, token: mdFieldDef) -> Result<(String, TypeSignature), Error> {
        let (mut signature, mut len) = (ptr::null(), 0);
        let name = read_name("GetFieldProps", |name, name_len| {
            // SAFETY: The buffer has this length, and the call may leave out what isn't asked for.
            unsafe {
                self.import.GetFieldProps(
                    token,
                    ptr::null_mut(),
                    name,
                    name_len,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    &mut signature,
                    &mut len,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            }
        })?;
        // SAFETY: The call has returned a signature with its length, which lives as long as the module.
        let signature = unsafe { slice::from_raw_parts(signature, len as usize) };
        match Signature::parse(signature)? {
            Signature::Field(signature) => Ok((name, signature)),
            _ => Err(clr_profiler_il::Error::from(ErrorKind::InvalidSignature).into()),
        }
    }

    /// Returns how many local variables a signature has, and the bytes behind that number.
    pub(crate) fn locals(&self, locals: Token) -> Result<(u16, &[u8]), Error> {
        if locals.is_nil() {
            return Ok((0, &[]));
        }
        let invalid = || clr_profiler_il::Error::from(ErrorKind::InvalidSignature);
        let (mut signature, mut len) = (ptr::null(), 0);
        // SAFETY: There is room for the signature and its length.
        check("GetSigFromToken", unsafe {
            self.import
                .GetSigFromToken(locals.as_raw(), &mut signature, &mut len)
        })?;
        // SAFETY: The call has returned a signature with its length, which lives as long as the module.
        let signature = unsafe { slice::from_raw_parts(signature, len as usize) };
        let kind = CorCallingConvention::IMAGE_CEE_CS_CALLCONV_LOCAL_SIG.bits();
        let signature = signature.strip_prefix(&[kind]).ok_or_else(invalid)?;
        let (count, len) = uncompress_data(signature).ok_or_else(invalid)?;
        Ok((count as u16, &signature[len..]))
    }

    /// Returns a signature with more local variables behind the old ones.
    pub(crate) fn add_locals(
        &self,
        runtime: &ICorProfilerInfo10,
        locals: Token,
        added: &[Vec<u8>],
    ) -> Result<Token, Error> {
        let (count, old) = self.locals(locals)?;
        let count = compress_data(u32::from(count) + added.len() as u32)
            .ok_or_else(|| clr_profiler_il::Error::from(ErrorKind::InvalidSignature))?;
        let kind = CorCallingConvention::IMAGE_CEE_CS_CALLCONV_LOCAL_SIG.bits();
        let signature = [&[kind], &count[..], old, &added.concat()].concat();
        Ok(self.signature_token(runtime, &signature)?)
    }

    /// Returns a token for a signature, which the module gets if it has none like it.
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

    /// Returns a token for a type, which the module gets if it has none like it.
    pub(crate) fn type_token(
        &self,
        runtime: &ICorProfilerInfo10,
        signature: &[u8],
    ) -> Result<Token, CallError> {
        let emit: IMetaDataEmit = open_metadata(runtime, self.id, CorOpenFlags::ofWrite)?;
        let (len, mut token) = (signature.len() as ULONG, 0);
        // SAFETY: The signature has this length, and there is room for the token.
        check("GetTokenFromTypeSpec", unsafe {
            emit.GetTokenFromTypeSpec(signature.as_ptr(), len, &mut token)
        })?;
        Ok(Token::from_raw(token))
    }

    /// Returns a token for a class of another module, which this one gets if it has none.
    fn import(&self, runtime: &ICorProfilerInfo10, class: Class<'_>) -> Result<Token, CallError> {
        let emit: IMetaDataEmit = open_metadata(runtime, self.id, CorOpenFlags::ofWrite)?;
        let assembly: IMetaDataAssemblyEmit = query("QueryInterface", &emit)?;
        let from = class.module;
        let from_assembly: IMetaDataAssemblyImport = query("QueryInterface", &from.import)?;
        let mut token = 0;
        // SAFETY: All interfaces are alive, the hash may be left out, and there is room for the token.
        check("DefineImportType", unsafe {
            emit.DefineImportType(
                from_assembly.as_raw().as_ptr().cast(),
                ptr::null(),
                0,
                from.import.as_raw().as_ptr().cast(),
                class.token,
                assembly.as_raw().as_ptr().cast(),
                &mut token,
            )
        })?;
        // SAFETY: The module is from the runtime, and nothing else changes its metadata meanwhile.
        check("ApplyMetaData", unsafe { runtime.ApplyMetaData(self.id) })?;
        Ok(Token::from_raw(token))
    }

    /// Returns a token for a method of the class behind another token.
    fn member_token(
        &self,
        runtime: &ICorProfilerInfo10,
        class: Token,
        name: &str,
        signature: &[u8],
    ) -> Result<Token, CallError> {
        let emit: IMetaDataEmit = open_metadata(runtime, self.id, CorOpenFlags::ofWrite)?;
        let (name, mut token) = (to_utf16(name), 0);
        let len = signature.len() as ULONG;
        // SAFETY: The name ends with a null, the signature has this length, and there is room for the token.
        check("DefineMemberRef", unsafe {
            let signature = signature.as_ptr();
            emit.DefineMemberRef(class.as_raw(), name.as_ptr(), signature, len, &mut token)
        })?;
        // SAFETY: The module is from the runtime, and nothing else changes its metadata meanwhile.
        check("ApplyMetaData", unsafe { runtime.ApplyMetaData(self.id) })?;
        Ok(Token::from_raw(token))
    }

    /// Returns the flags of each `T` of a generic class or method.
    fn type_parameters(&self, owner: mdToken) -> Result<Vec<u32>, CallError> {
        let import: IMetaDataImport2 = query("QueryInterface", &self.import)?;
        let tokens = self.tokens("EnumGenericParams", |list, token, count| {
            // SAFETY: There is room for one parameter and the count.
            unsafe { import.EnumGenericParams(list, owner, token, 1, count) }
        })?;
        let mut all = vec![0; tokens.len()];
        for token in tokens {
            let (mut place, mut flags) = (0, 0);
            // SAFETY: There is room for what is asked for, and the call may leave out the rest.
            check("GetGenericParamProps", unsafe {
                import.GetGenericParamProps(
                    token,
                    &mut place,
                    &mut flags,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    0,
                    ptr::null_mut(),
                )
            })?;
            if let Some(one) = all.get_mut(place as usize) {
                *one = flags;
            }
        }
        Ok(all)
    }

    /// Collects the tokens that `next` puts into its second argument, until it counts none.
    fn tokens(
        &self,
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
        unsafe { self.import.CloseEnum(list) };
        result.map(|()| tokens)
    }
}

impl PartialEq for Module {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<'a> Class<'a> {
    /// Returns every overload of a method that the class doesn't inherit.
    pub(crate) fn methods(self, name_text: &str) -> Result<Vec<Method<'a>>, Error> {
        let (import, name) = (&self.module.import, to_utf16(name_text));
        let tokens = self
            .module
            .tokens("EnumMethodsWithName", |list, token, count| {
                // SAFETY: The name ends with a null, and there is room for one method and the count.
                unsafe {
                    import.EnumMethodsWithName(list, self.token, name.as_ptr(), token, 1, count)
                }
            })?;
        let methods = tokens.into_iter().map(|token| self.method(token));
        methods
            .map(|method| {
                let name = name_text.to_owned();
                Ok(Method { name, ..method? })
            })
            .collect()
    }

    fn method(self, token: mdMethodDef) -> Result<Method<'a>, Error> {
        let (mut attributes, mut flags) = (0, 0);
        let (mut signature, mut len) = (ptr::null(), 0);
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
                &mut flags,
            )
        })?;
        // SAFETY: The call has returned a signature with its length, which lives as long as the module.
        let signature = unsafe { slice::from_raw_parts(signature, len as usize) };
        self.describe_method(token, signature, attributes, flags)
    }

    /// Returns a static method that the class doesn't have yet.
    pub(crate) fn static_method(self, signature: &[u8]) -> Result<Method<'a>, Error> {
        self.describe_method(0, signature, CorMethodAttr::mdStatic.bits(), 0)
    }

    fn describe_method(
        self,
        token: mdMethodDef,
        signature: &[u8],
        attributes: u32,
        flags: u32,
    ) -> Result<Method<'a>, Error> {
        let result_signature = result_type(signature).ok_or(ErrorKind::InvalidSignature);
        let result_signature = result_signature.map_err(clr_profiler_il::Error::from)?;
        let Signature::Method(signature) = Signature::parse(signature)? else {
            return Err(clr_profiler_il::Error::from(ErrorKind::InvalidSignature).into());
        };
        let mut parameters = signature.parameters;
        let mut read_only: Vec<_> = (0..=parameters.len())
            .map(|number| self.module.is_read_only(token, number))
            .collect();
        if attributes & CorMethodAttr::mdStatic.bits() == 0 {
            parameters.insert(0, self.this()?);
            read_only.insert(1, self.keeps_this(token, attributes));
        }
        Ok(Method {
            class: self,
            token,
            name: String::new(),
            parameters,
            result: signature.return_type,
            result_signature: result_signature.to_vec(),
            read_only,
            attributes,
            is_runtime_async: flags & RUNTIME_ASYNC != 0,
        })
    }

    /// Returns whether a method changes nothing about its struct, which can then be in memory that nothing may write to.
    fn keeps_this(self, method: mdMethodDef, attributes: u32) -> bool {
        let is_marked = |owner| self.module.attribute(owner, READ_ONLY[0]).is_some();
        // The constructor of a `readonly` struct still sets its fields.
        let is_constructor = attributes & CorMethodAttr::mdRTSpecialName.bits() != 0;
        is_marked(method) || !is_constructor && is_marked(self.token)
    }

    /// Returns the type of `this`, which is a reference to the value in the methods of a struct.
    fn this(self) -> Result<TypeSignature, CallError> {
        let value_type = self.is_struct()?;
        let token = Token::from_raw(self.token);
        let count = self.module.type_parameters(self.token)?.len() as u32;
        let this = if count == 0 {
            TypeSignature::Class { value_type, token }
        } else {
            TypeSignature::GenericInstance {
                value_type,
                token,
                arguments: own_types(count),
            }
        };
        Ok(if value_type {
            TypeSignature::ByRef(this.into())
        } else {
            this
        })
    }

    /// Returns whether it is a struct or an enum.
    pub(crate) fn is_struct(self) -> Result<bool, CallError> {
        Ok(match self.base()?.as_deref() {
            Some("System.Enum") => true,
            // The base class of all enums is a class itself.
            Some("System.ValueType") => {
                self.module.class_name(Token::from_raw(self.token))? != "System.Enum"
            }
            _ => false,
        })
    }

    pub(crate) fn is_interface(self) -> Result<bool, CallError> {
        let (attributes, _) = self.props()?;
        Ok(attributes & CorTypeAttr::tdInterface.bits() != 0)
    }

    /// Returns whether .NET code makes objects of it with a constructor and nothing else.
    pub(crate) fn has_constructor(self) -> Result<bool, CallError> {
        let is_abstract = self.props()?.0 & CorTypeAttr::tdAbstract.bits() != 0;
        Ok(!is_abstract && !self.is_delegate()? && !self.is_struct()?)
    }

    pub(crate) fn is_delegate(self) -> Result<bool, CallError> {
        Ok(self.base()?.as_deref() == Some("System.MulticastDelegate"))
    }

    /// Returns a token for the class in the code of another one.
    pub(crate) fn token_for(self, user: Self, program: &Program) -> Result<Token, CallError> {
        if self.module == user.module {
            Ok(Token::from_raw(self.token))
        } else {
            user.module.import(&program.runtime, self)
        }
    }

    /// Returns the classes around it, after itself.
    fn enclosing(self) -> impl Iterator<Item = Self> {
        iter::successors(Some(self), |class| class.outer())
    }

    /// Returns whether code of another class can use it, where a protected one counts as private.
    fn is_visible_to(self, user: Self) -> Result<bool, CallError> {
        let kind = CorTypeAttr::tdVisibilityMask.bits() & self.props()?.0;
        let is_here = self.module == user.module;
        let Some(outer) = self.outer() else {
            return Ok(is_here || kind == CorTypeAttr::tdPublic.bits());
        };
        if user.enclosing().any(|class| class == outer) {
            return Ok(true);
        }
        let assembly = [
            CorTypeAttr::tdNestedAssembly.bits(),
            CorTypeAttr::tdNestedFamORAssem.bits(),
        ];
        let is_shown =
            kind == CorTypeAttr::tdNestedPublic.bits() || is_here && assembly.contains(&kind);
        Ok(is_shown && outer.is_visible_to(user)?)
    }

    /// Returns the class around a nested one.
    fn outer(self) -> Option<Self> {
        let mut outer = 0;
        // SAFETY: There is room for the outer class, without which the call fails.
        let result = unsafe {
            self.module
                .import
                .GetNestedClassProps(self.token, &mut outer)
        };
        check("GetNestedClassProps", result).ok()?;
        Some(Self {
            module: self.module,
            token: outer,
        })
    }

    /// Returns the attributes and the base class, which is nil if there is none.
    fn props(self) -> Result<(u32, Token), CallError> {
        let (mut attributes, mut base) = (0, 0);
        // SAFETY: There is room for what is asked for, and the call may leave out the rest.
        check("GetTypeDefProps", unsafe {
            self.module.import.GetTypeDefProps(
                self.token,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &mut attributes,
                &mut base,
            )
        })?;
        Ok((attributes, Token::from_raw(base)))
    }

    /// Returns the full name of the base class, unless there is none or it is generic.
    fn base(self) -> Result<Option<String>, CallError> {
        let (_, base) = self.props()?;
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
        match self.field_type("value__")? {
            TypeSignature::Primitive(element) => Some(keyword(element)),
            _ => None,
        }
    }

    /// Returns the C# keyword for a class of the runtime that has one, which signatures use for everything but `this`.
    fn built_in_keyword(self) -> Option<&'static str> {
        if self.module.assembly != CORE_LIBRARY {
            return None;
        }
        let name = self.module.class_name(Token::from_raw(self.token)).ok()?;
        let found = KEYWORDS.iter().find(|(.., class)| *class == name);
        found.map(|(_, keyword, _)| *keyword)
    }

    /// Returns the type of a field that the class doesn't inherit.
    pub(crate) fn field_type(self, name: &str) -> Option<TypeSignature> {
        let (import, name) = (&self.module.import, to_utf16(name));
        let tokens = self
            .module
            .tokens("EnumFieldsWithName", |list, token, count| {
                // SAFETY: The name ends with a null, and there is room for one field and the count.
                unsafe {
                    import.EnumFieldsWithName(list, self.token, name.as_ptr(), token, 1, count)
                }
            });
        let (_, signature) = self.module.field_props(*tokens.ok()?.first()?).ok()?;
        Some(signature)
    }

    /// Makes the program load the class with these types, and returns the ID that it has from then on.
    pub(crate) fn load(
        self,
        runtime: &ICorProfilerInfo10,
        arguments: &[ClassID],
    ) -> Result<ClassID, CallError> {
        let mut id = 0;
        // SAFETY: All classes are from the runtime, and there is room for the ID.
        check("GetClassFromTokenAndTypeArgs", unsafe {
            runtime.GetClassFromTokenAndTypeArgs(
                self.module.id,
                self.token,
                arguments.len() as ULONG,
                arguments.as_ptr(),
                &mut id,
            )
        })?;
        Ok(id)
    }
}

impl<'a> Instance<'a> {
    fn load(&self, program: &Program) -> Result<ClassID, Error> {
        let arguments = self.arguments.iter();
        let arguments: Vec<_> = arguments
            .map(|one| CsType::with_types(program, one.module, &one.signature, &one.types).load())
            .collect::<Result<_, _>>()?;
        Ok(self.class.load(&program.runtime, &arguments)?)
    }
}

impl Field<'_> {
    pub(crate) fn cs_type<'a>(&'a self, program: &'a Program) -> CsType<'a> {
        CsType::with_types(program, self.module, &self.signature, &self.types)
    }
}

impl<'a> Method<'a> {
    /// Returns the code as the compiler made it, whatever a hook has added since.
    pub(crate) fn code(&self, runtime: &ICorProfilerInfo10) -> Result<&'a [u8], CallError> {
        let (mut code, mut len) = (ptr::null(), 0);
        // SAFETY: The method is from the runtime, and there is room for both results.
        check("GetILFunctionBody", unsafe {
            runtime.GetILFunctionBody(self.class.module.id, self.token, &mut code, &mut len)
        })?;
        // SAFETY: The call has returned the code with its length, which lives as long as the module.
        Ok(unsafe { slice::from_raw_parts(code, len as usize) })
    }

    /// Returns the types of its parameters without that of `this`.
    pub(crate) fn describe_parameters(&self, program: &Program) -> String {
        let parameters = self.types(program).skip(1 + usize::from(!self.is_static()));
        let names: Vec<_> = parameters.map(CsType::describe).collect();
        names.join(", ")
    }

    /// Returns the types of its result and then of all parameters.
    pub(crate) fn types<'b>(
        &'b self,
        program: &'b Program,
    ) -> impl Iterator<Item = CsType<'b>> + 'b {
        let all = iter::once(&self.result).chain(&self.parameters);
        all.zip(&self.read_only).map(|(one, is_read_only)| CsType {
            is_read_only: *is_read_only,
            ..CsType::new(program, self.class.module, one)
        })
    }

    /// Returns the same code as that of a method which takes nothing and returns a value of this type.
    ///
    /// The code belongs to the class `user`.
    pub(crate) fn of_value(
        &self,
        value: Argument<'a>,
        user: Class<'a>,
        program: &Program,
    ) -> Result<Self, Error> {
        Ok(Self {
            class: user,
            token: self.token,
            name: self.name.clone(),
            parameters: Vec::new(),
            result_signature: value.cs_type(program).encode(user)?,
            result: value.signature,
            read_only: vec![false],
            attributes: self.attributes,
            is_runtime_async: false,
        })
    }

    /// Returns whether a type is a `T` that can also be a `ref struct`, which never becomes an object.
    pub(crate) fn allows_ref_struct(&self, cs_type: CsType<'_>) -> Result<bool, CallError> {
        let TypeSignature::GenericParameter { method, index } = cs_type.signature else {
            return Ok(false);
        };
        let owner = if *method {
            self.token
        } else {
            self.class.token
        };
        let parameters = self.class.module.type_parameters(owner)?;
        let flags = parameters.get(*index as usize);
        Ok(flags.is_some_and(|flags| flags & ALLOWS_REF_STRUCT != 0))
    }

    pub(crate) fn is_static(&self) -> bool {
        self.attributes & CorMethodAttr::mdStatic.bits() != 0
    }

    /// Returns whether it has type parameters of its own, besides those of its class.
    pub(crate) fn has_own_types(&self) -> Result<bool, CallError> {
        let types = self.class.module.type_parameters(self.token)?;
        Ok(!types.is_empty())
    }

    /// Returns whether code of another class can call it, where a protected one counts as private.
    pub(crate) fn is_visible_to(&self, user: Class<'_>) -> bool {
        let kind = self.attributes & CorMethodAttr::mdMemberAccessMask.bits();
        let assembly = [
            CorMethodAttr::mdAssem.bits(),
            CorMethodAttr::mdFamORAssem.bits(),
        ];
        kind == CorMethodAttr::mdPublic.bits()
            || self.class.module == user.module && assembly.contains(&kind)
            || user.enclosing().any(|class| class == self.class)
    }

    /// Returns a token for this constructor of a type in the code of another class.
    pub(crate) fn token_for(
        &self,
        made: CsType<'_>,
        user: Class<'_>,
        program: &Program,
    ) -> Result<Token, Error> {
        self.token_with(made, user, program, &[])
    }

    /// Returns a token for this method of a type in the code of another class, with its own types if it is generic.
    pub(crate) fn token_with(
        &self,
        made: CsType<'_>,
        user: Class<'_>,
        program: &Program,
        types: &[&[u8]],
    ) -> Result<Token, Error> {
        let number = |number: usize| {
            let invalid = || clr_profiler_il::Error::from(ErrorKind::InvalidSignature);
            compress_data(number as u32).ok_or_else(invalid)
        };
        let token = self.token_without(made, user, program, types.len())?;
        if types.is_empty() {
            return Ok(token);
        }
        let kind = CorCallingConvention::IMAGE_CEE_CS_CALLCONV_GENERICINST.bits();
        let signature = [&[kind], &number(types.len())?[..], &types.concat()].concat();
        let module = user.module;
        let runtime = &program.runtime;
        let emit: IMetaDataEmit2 = open_metadata(runtime, module.id, CorOpenFlags::ofWrite)?;
        let (len, mut spec) = (signature.len() as ULONG, 0);
        // SAFETY: The signature has this length, and there is room for the token.
        check("DefineMethodSpec", unsafe {
            emit.DefineMethodSpec(token.as_raw(), signature.as_ptr(), len, &mut spec)
        })?;
        // SAFETY: The module is from the runtime, and nothing else changes its metadata meanwhile.
        check("ApplyMetaData", unsafe { runtime.ApplyMetaData(module.id) })?;
        Ok(Token::from_raw(spec))
    }

    /// Returns the same without the types of a method that needs this many.
    fn token_without(
        &self,
        made: CsType<'_>,
        user: Class<'_>,
        program: &Program,
        types: usize,
    ) -> Result<Token, Error> {
        // This also checks whether the method has access to the class.
        let encoded = made.encode(user)?;
        let is_generic = matches!(made.signature, TypeSignature::GenericInstance { .. });
        if !is_generic && self.class.module == user.module {
            return Ok(Token::from_raw(self.token));
        }
        let runtime = &program.runtime;
        let class = if is_generic {
            user.module.type_token(runtime, &encoded)?
        } else {
            self.class.token_for(user, program)?
        };
        let invalid = || clr_profiler_il::Error::from(ErrorKind::InvalidSignature);
        let number = |number: usize| compress_data(number as u32).ok_or_else(invalid);
        let is_static = self.is_static();
        let parameters = &self.parameters[usize::from(!is_static)..];
        let mut signature = vec![0];
        if !is_static {
            signature[0] |= CorCallingConvention::IMAGE_CEE_CS_CALLCONV_HASTHIS.bits();
        }
        if types > 0 {
            signature[0] |= CorCallingConvention::IMAGE_CEE_CS_CALLCONV_GENERIC.bits();
            signature.extend(number(types)?);
        }
        signature.extend(number(parameters.len())?);
        for parameter in [&self.result].into_iter().chain(parameters) {
            signature.extend(self.modifiers(parameter, user, program)?);
            // Each `T` stays one, because the class or the method says what it is.
            signature.extend(CsType::new(program, self.class.module, parameter).encode(user)?);
        }
        Ok(user
            .module
            .member_token(runtime, class, &self.name, &signature)?)
    }

    /// Returns the bytes of the modifiers in front of a type, as the result of an `init` setter has one.
    ///
    /// They only matter to compilers, but the runtime finds no method without them.
    fn modifiers(
        &self,
        mut signature: &TypeSignature,
        user: Class<'_>,
        program: &Program,
    ) -> Result<Vec<u8>, Error> {
        let (module, mut bytes) = (self.class.module, Vec::new());
        while let TypeSignature::Modifier {
            required,
            token,
            element,
        } = signature
        {
            let token = if module == user.module {
                *token
            } else {
                let class = program.resolve(module, *token);
                let class = class.ok_or_else(|| {
                    Error::Unknown(module.class_name(*token).unwrap_or_else(|_| "?".to_owned()))
                })?;
                class.token_for(user, program)?
            };
            let kind = if *required {
                CorElementType::ELEMENT_TYPE_CMOD_REQD
            } else {
                CorElementType::ELEMENT_TYPE_CMOD_OPT
            };
            bytes.push(kind.0 as u8);
            bytes.extend(compress_token(token).ok_or(Error::Classes)?);
            signature = element;
        }
        Ok(bytes)
    }
}

impl<'a> CsType<'a> {
    pub(crate) fn new(
        program: &'a Program,
        module: &'a Module,
        signature: &'a TypeSignature,
    ) -> Self {
        Self::with_types(program, module, signature, &[])
    }

    /// Returns a type in which each `T` stands for one of the given types.
    fn with_types(
        program: &'a Program,
        module: &'a Module,
        signature: &'a TypeSignature,
        types: &'a [Argument<'a>],
    ) -> Self {
        match signature {
            // Modifiers such as that of `in` only matter to compilers.
            TypeSignature::Modifier { element, .. } => {
                Self::with_types(program, module, element, types)
            }
            TypeSignature::GenericParameter {
                method: false,
                index,
            } if let Some(argument) = types.get(*index as usize) => {
                let Argument {
                    module,
                    signature,
                    types,
                } = argument;
                Self::with_types(program, module, signature, types)
            }
            _ => Self {
                program,
                module,
                signature,
                types,
                is_read_only: false,
            },
        }
    }

    /// Returns a type that is part of this one.
    fn part(self, signature: &'a TypeSignature) -> Self {
        Self::with_types(self.program, self.module, signature, self.types)
    }

    /// Returns the type behind a `ref`, `out` or `in`.
    pub(crate) fn referenced(self) -> Option<Self> {
        match self.signature {
            TypeSignature::ByRef(target) => Some(self.part(target)),
            _ => None,
        }
    }

    /// Returns the type behind a `ref` or `out`, which can be changed there.
    pub(crate) fn referenced_to_change(self) -> Option<Self> {
        self.referenced().filter(|_| !self.is_read_only)
    }

    /// Returns the type of the elements of an array with one dimension.
    pub(crate) fn element(self) -> Option<Self> {
        match self.signature {
            TypeSignature::Vector(element) => Some(self.part(element)),
            _ => None,
        }
    }

    fn class(self) -> Option<Class<'a>> {
        match self.signature {
            TypeSignature::Class { token, .. } | TypeSignature::GenericInstance { token, .. } => {
                self.program.resolve(self.module, *token)
            }
            _ => None,
        }
    }

    /// Returns the class of a struct together with its types.
    pub(crate) fn instance(self) -> Result<Instance<'a>, Error> {
        let arguments = match self.signature {
            TypeSignature::GenericInstance { arguments, .. } => &arguments[..],
            _ => &[],
        };
        let arguments = arguments.iter().map(|one| {
            let CsType {
                module,
                signature,
                types,
                ..
            } = self.part(one);
            let (signature, types) = (signature.clone(), types.to_vec());
            Argument {
                module,
                signature,
                types,
            }
        });
        let class = self.class();
        Ok(Instance {
            class: class.ok_or_else(|| Error::Unknown(self.describe()))?,
            arguments: arguments.collect(),
        })
    }

    /// Makes the program load the class of the type, and returns its ID.
    pub(crate) fn load(self) -> Result<ClassID, Error> {
        let program = self.program;
        match self.signature {
            TypeSignature::Class { .. } | TypeSignature::GenericInstance { .. } => {
                self.instance()?.load(program)
            }
            TypeSignature::Primitive(_) => {
                let named = KEYWORDS
                    .iter()
                    .find(|(_, one, _)| Some(*one) == self.keyword());
                let (.., name) = named.ok_or_else(|| Error::Unknown(self.describe()))?;
                Ok(program.find_core(name)?.load(&program.runtime, &[])?)
            }
            // The runtime can't look up arrays, but in memory a struct is the same for all objects.
            _ => Ok(program
                .find_core("System.Object")?
                .load(&program.runtime, &[])?),
        }
    }

    /// Returns the types of all objects in a struct with their places, for the code of a class.
    pub(crate) fn objects(self, user: Class<'_>) -> Result<Vec<(usize, Vec<u8>)>, Error> {
        let mut objects = Vec::new();
        if !self.is_struct() {
            return Ok(objects);
        }
        for field in self.program.layout(&self.instance()?)?.fields {
            let cs_type = field.cs_type(self.program);
            if cs_type.is_object() {
                objects.push((field.offset, cs_type.encode(user)?));
            }
            let inner = cs_type.objects(user)?.into_iter();
            objects.extend(inner.map(|(offset, one)| (field.offset + offset, one)));
        }
        Ok(objects)
    }

    /// Returns the bytes of the type for the code of a class, whose module learns about classes that it doesn't know.
    pub(crate) fn encode(self, user: Class<'_>) -> Result<Vec<u8>, Error> {
        let invalid = || clr_profiler_il::Error::from(ErrorKind::InvalidSignature);
        let number = |number: usize| compress_data(number as u32).ok_or_else(invalid);
        let class = |value_type: bool, token| -> Result<Vec<u8>, Error> {
            let class = self.class();
            // The JIT would make the method throw an exception.
            if let Some(class) = class
                && !class.is_visible_to(user)?
            {
                return Err(Error::Hidden(self.module.class_name(token)?));
            }
            let token = if self.module == user.module {
                token
            } else {
                let class = class.ok_or_else(|| Error::Unknown(self.describe()))?;
                class.token_for(user, self.program)?
            };
            let kind = if value_type {
                CorElementType::ELEMENT_TYPE_VALUETYPE
            } else {
                CorElementType::ELEMENT_TYPE_CLASS
            };
            let token = compress_token(token).ok_or_else(invalid)?;
            Ok([vec![kind.0 as u8], token].concat())
        };
        let part = |kind: CorElementType, part| -> Result<Vec<u8>, Error> {
            Ok([vec![kind.0 as u8], self.part(part).encode(user)?].concat())
        };
        match self.signature {
            TypeSignature::Primitive(element) => Ok(vec![*element]),
            TypeSignature::Class { value_type, token } => class(*value_type, *token),
            TypeSignature::Pointer(target) => part(CorElementType::ELEMENT_TYPE_PTR, target),
            TypeSignature::ByRef(target) => part(CorElementType::ELEMENT_TYPE_BYREF, target),
            TypeSignature::Vector(element) => part(CorElementType::ELEMENT_TYPE_SZARRAY, element),
            TypeSignature::Array { element, rank, .. } => {
                let mut bytes = part(CorElementType::ELEMENT_TYPE_ARRAY, element)?;
                bytes.extend(number(*rank as usize)?);
                // C# gives no sizes, and says of each dimension that it starts at 0.
                bytes.push(0);
                bytes.extend(number(*rank as usize)?);
                bytes.extend(iter::repeat_n(0, *rank as usize));
                Ok(bytes)
            }
            TypeSignature::GenericParameter { method, index } => {
                let kind = if *method {
                    CorElementType::ELEMENT_TYPE_MVAR
                } else {
                    CorElementType::ELEMENT_TYPE_VAR
                };
                Ok([vec![kind.0 as u8], number(*index as usize)?].concat())
            }
            TypeSignature::GenericInstance {
                value_type,
                token,
                arguments,
            } => {
                let mut bytes = vec![CorElementType::ELEMENT_TYPE_GENERICINST.0 as u8];
                bytes.extend(class(*value_type, *token)?);
                bytes.extend(number(arguments.len())?);
                for argument in arguments {
                    bytes.extend(self.part(argument).encode(user)?);
                }
                Ok(bytes)
            }
            _ => Err(Error::Unknown(self.describe())),
        }
    }

    /// Writes the type like C# does, except for the number of types in the name of a generic one.
    pub(crate) fn describe(self) -> String {
        let describe = |part| self.part(part).describe();
        let name = |token| {
            let name = self.module.class_name(token);
            name.unwrap_or_else(|_| "?".to_owned())
        };
        match self.signature {
            TypeSignature::Primitive(element) => keyword(*element).to_owned(),
            TypeSignature::Class { token, .. } => name(*token),
            TypeSignature::Pointer(target) => format!("{}*", describe(target)),
            TypeSignature::ByRef(target) if self.is_read_only => {
                format!("ref readonly {}", describe(target))
            }
            TypeSignature::ByRef(target) => format!("ref {}", describe(target)),
            TypeSignature::Vector(element) => format!("{}[]", describe(element)),
            TypeSignature::Array { element, rank, .. } => {
                let commas = ",".repeat((*rank as usize).saturating_sub(1));
                format!("{}[{commas}]", describe(element))
            }
            TypeSignature::GenericParameter { .. } => "T".to_owned(),
            TypeSignature::GenericInstance {
                token, arguments, ..
            } => {
                let arguments: Vec<_> = arguments.iter().map(describe).collect();
                format!("{}<{}>", name(*token), arguments.join(", "))
            }
            TypeSignature::FunctionPointer(_) => "delegate*".to_owned(),
            TypeSignature::Modifier { element, .. } | TypeSignature::Pinned(element) => {
                describe(element)
            }
        }
    }

    /// Returns whether it has a `T` that can stand for several types.
    pub(crate) fn is_open(self) -> bool {
        match self.signature {
            TypeSignature::GenericParameter { .. } => true,
            TypeSignature::GenericInstance { arguments, .. } => {
                arguments.iter().any(|one| self.part(one).is_open())
            }
            TypeSignature::Vector(part)
            | TypeSignature::Pointer(part)
            | TypeSignature::Array { element: part, .. } => self.part(part).is_open(),
            _ => false,
        }
    }

    /// Returns whether it is the struct with this full name, which has its types if it is generic.
    #[must_use]
    pub fn is_struct_named(self, name: &str) -> bool {
        self.is_struct() && self.is_named(name)
    }

    /// Returns whether it is the type with this full name.
    pub(crate) fn is_named(self, name: &str) -> bool {
        let named = self.program.find_argument(name);
        named.is_ok_and(|one| self.is_same(one.cs_type(self.program)))
    }

    /// Returns whether two types are the same, where one with a `T` equals none.
    fn is_same(self, other: CsType<'_>) -> bool {
        match (self.signature, other.signature) {
            (TypeSignature::Vector(one), TypeSignature::Vector(two)) => {
                self.part(one).is_same(other.part(two))
            }
            (TypeSignature::Primitive(one), TypeSignature::Primitive(two)) => one == two,
            (
                TypeSignature::GenericInstance { arguments, .. },
                TypeSignature::GenericInstance {
                    arguments: others, ..
                },
            ) => {
                let mut pairs = arguments.iter().zip(others);
                self.class().is_some_and(|one| other.class() == Some(one))
                    && arguments.len() == others.len()
                    && pairs.all(|(one, two)| self.part(one).is_same(other.part(two)))
            }
            (TypeSignature::Class { .. }, TypeSignature::Class { .. }) => {
                self.class().is_some_and(|one| other.class() == Some(one))
            }
            _ => false,
        }
    }

    /// Returns whether every object of this type is one of the class with this full name.
    #[must_use]
    pub fn is_always(self, name: &str) -> bool {
        self.is_object()
            && self.class().is_some_and(|own| {
                let classes = self.program.find_all(name);
                classes.iter().any(|one| self.program.inherits(own, *one))
            })
    }

    /// Returns whether an object of this type can be one of the class with this full name.
    fn can_be(self, name: &str) -> bool {
        let own = self.class();
        let is_open = own.map_or(self.keyword() == Some("object"), |own| {
            own.is_interface().unwrap_or(false)
        });
        let related = |one: Class<'a>| {
            own.is_some_and(|own| {
                self.program.inherits(own, one) || self.program.inherits(one, own)
            })
        };
        let classes = self.program.find_all(name);
        self.is_object()
            && classes
                .into_iter()
                .any(|one| !one.is_struct().unwrap_or(true) && (is_open || related(one)))
    }

    /// Returns whether a new object of the class, or the struct, with this name can be of this type.
    #[must_use]
    pub fn takes(self, name: &str) -> bool {
        let classes = self.program.find_all(split_arguments(name).0);
        let takes = |own: Class<'a>| {
            let mut classes = classes.iter();
            own.is_interface().unwrap_or(false)
                || classes.any(|one| self.program.inherits(*one, own))
        };
        self.is_struct_named(name)
            || self.is_object() && self.class().map_or(self.keyword() == Some("object"), takes)
    }

    /// Returns whether it is the type with this name, or takes an object of that class.
    #[must_use]
    pub fn gets(self, name: &str) -> bool {
        self.describe() == name || self.takes(name)
    }

    /// Returns whether it can lead to an object of the class, or to the struct, with this full name.
    #[must_use]
    pub fn leads_to(self, name: &str) -> bool {
        self.can_be(name) || self.referenced().unwrap_or(self).is_struct_named(name)
    }

    /// Returns the C# keyword for a built-in type, for the numbers of an enum or for a pointer.
    pub(crate) fn keyword(self) -> Option<&'static str> {
        match self.signature {
            TypeSignature::Primitive(element) => Some(keyword(*element)),
            TypeSignature::Class { .. } | TypeSignature::GenericInstance { .. } => {
                let class = self.class()?;
                class.enum_keyword().or_else(|| class.built_in_keyword())
            }
            TypeSignature::Pointer(_) | TypeSignature::FunctionPointer(_) => Some("nuint"),
            _ => None,
        }
    }

    /// Returns whether it is a `T` that can be a different type in each call.
    pub(crate) fn is_parameter(self) -> bool {
        matches!(self.signature, TypeSignature::GenericParameter { .. })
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

    /// Returns whether it is a struct, which enums aren't.
    pub(crate) fn is_struct(self) -> bool {
        let is_value = matches!(
            self.signature,
            TypeSignature::Class {
                value_type: true,
                ..
            } | TypeSignature::GenericInstance {
                value_type: true,
                ..
            }
        );
        is_value && self.class().and_then(Class::enum_keyword).is_none()
    }
}

/// Returns the size of an object or struct, and the fields that its own class adds by their places.
fn offsets(
    runtime: &ICorProfilerInfo10,
    class: ClassID,
) -> Result<(usize, Vec<COR_FIELD_OFFSET>), CallError> {
    let (mut count, mut size) = (0, 0);
    // SAFETY: Without a buffer, the call returns no more than the count and the size.
    check("GetClassLayout", unsafe {
        runtime.GetClassLayout(class, ptr::null_mut(), 0, &mut count, &mut size)
    })?;
    let mut fields = Vec::with_capacity(count as usize);
    // SAFETY: The buffer has room for this many fields.
    check("GetClassLayout", unsafe {
        runtime.GetClassLayout(
            class,
            fields.as_mut_ptr(),
            count,
            &mut count,
            ptr::null_mut(),
        )
    })?;
    // SAFETY: The call has written this many fields.
    unsafe { fields.set_len(count as usize) };
    fields.sort_by_key(|field: &COR_FIELD_OFFSET| field.ulOffset);
    Ok((size as usize, fields))
}

/// Returns the types that a generic class with this many calls its own `T`s.
fn own_types(count: u32) -> Vec<TypeSignature> {
    let method = false;
    (0..count)
        .map(|index| TypeSignature::GenericParameter { method, index })
        .collect()
}

/// Returns whether the name of a generic class lacks its types, whose number it ends with, as in ``List`1``.
pub(crate) fn is_open(name: &str) -> bool {
    name.contains('`') && split_arguments(name).1.is_empty()
}

/// Splits the name of a generic class from those of its types, which are missing for any other.
fn split_arguments(name: &str) -> (&str, Vec<&str>) {
    // The compiler also starts names of its own with it, such as those of the classes for lambdas.
    let is_own = |class: &str| class.is_empty() || class.ends_with(['+', '.', '!', '<']);
    let mut starts = name.match_indices('<').map(|(start, _)| start);
    let Some(start) = starts.find(|start| !is_own(&name[..*start])) else {
        return (name, Vec::new());
    };
    let (class, rest) = (&name[..start], &name[start + 1..]);
    let rest = rest.strip_suffix('>').unwrap_or(rest);
    let (mut arguments, mut depth, mut start) = (Vec::new(), 0, 0);
    for (index, one) in rest.char_indices() {
        match one {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => {
                arguments.push(rest[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    arguments.push(rest[start..].trim());
    (class, arguments)
}

/// Parses the signature of a type, which only fields have on its own.
fn parse_type(signature: &[u8]) -> Result<TypeSignature, clr_profiler_il::Error> {
    match Signature::parse(&[&[0x06], signature].concat())? {
        Signature::Field(signature) => Ok(signature),
        _ => Err(ErrorKind::InvalidSignature.into()),
    }
}

/// Returns the text that the data of an attribute starts with, behind the two bytes that every one has.
fn parse_attribute_text(data: &[u8]) -> Option<String> {
    let data = data.strip_prefix(&[1, 0])?;
    let (len, start) = uncompress_data(data)?;
    let text = data.get(start..)?.get(..len as usize)?;
    String::from_utf8(text.to_vec()).ok()
}

/// Returns the bytes of the result's type in the signature of a method, without modifiers.
fn result_type(signature: &[u8]) -> Option<&[u8]> {
    let (kind, mut rest) = signature.split_first()?;
    // The number of type parameters comes first, if it has any, and then that of all others.
    let is_generic = kind & CorCallingConvention::IMAGE_CEE_CS_CALLCONV_GENERIC.bits() != 0;
    for _ in 0..=u8::from(is_generic) {
        rest = &rest[uncompress_data(rest)?.1..];
    }
    let modifiers = [
        CorElementType::ELEMENT_TYPE_CMOD_REQD.0 as u8,
        CorElementType::ELEMENT_TYPE_CMOD_OPT.0 as u8,
    ];
    while modifiers.contains(rest.first()?) {
        rest = &rest[1 + uncompress_data(&rest[1..])?.1..];
    }
    if rest[0] == CorElementType::ELEMENT_TYPE_VOID.0 as u8 {
        return Some(&rest[..1]);
    }
    // No type starts with another one, so the shortest that makes sense is the right one.
    (1..=rest.len())
        .map(|len| &rest[..len])
        .find(|bytes| parse_type(bytes).is_ok())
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
    let found = KEYWORDS.iter().find(|(one, ..)| *one == element);
    found.map_or("?", |(_, keyword, _)| keyword)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_type_of_the_result() {
        // `ref readonly int` with one parameter, `List<string>[]` in a generic method and `void`.
        assert_eq!(
            result_type(&[0x00, 1, 0x1f, 0x05, 0x10, 0x08, 0x0e]),
            Some(&[0x10, 0x08][..])
        );
        let list = [0x1d, 0x15, 0x12, 0x09, 0x01, 0x0e];
        let method = [&[0x10, 1, 2][..], &list, &[0x08, 0x08]].concat();
        assert_eq!(result_type(&method), Some(&list[..]));
        assert_eq!(result_type(&[0x20, 0, 0x01]), Some(&[0x01][..]));
        assert_eq!(result_type(&[0x20, 0]), None);
    }

    #[test]
    fn reads_the_text_of_an_attribute() {
        let text = |data: &[u8]| parse_attribute_text(data);
        assert_eq!(text(&[1, 0, 2, b'A', b'+', 0, 0]).as_deref(), Some("A+"));
        assert_eq!(text(&[1, 0, 9, b'A']), None);
        assert_eq!(text(&[]), None);
    }

    #[test]
    fn splits_names_between_their_own_types() {
        let nested = "System.ValueTuple`2<System.Nullable`1<int>, A`2<B, C[]>[]>";
        let expected = vec!["System.Nullable`1<int>", "A`2<B, C[]>[]"];
        assert_eq!(split_arguments(nested), ("System.ValueTuple`2", expected));
        assert_eq!(split_arguments("A.B"), ("A.B", vec![]));
        assert_eq!(split_arguments("A`1<"), ("A`1", vec![""]));
        let lambda = "A+<>c+<<Run>b__0>d";
        assert_eq!(split_arguments(lambda), (lambda, vec![]));
        let generic = "A`1+<>c<B+<>c, int>";
        assert_eq!(split_arguments(generic), ("A`1+<>c", vec!["B+<>c", "int"]));
        assert!(is_open("A`1+<>c") && !is_open(generic));
    }
}
