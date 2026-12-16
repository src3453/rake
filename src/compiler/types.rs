#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Type {
    Int,
    Float,
    Bool,
    Text,
    Any,
    ScratchValue,
    ScratchList,
    Class(u32),
    Enum(u32),
    /// A Rake array (`Array<T>`). Each array variable owns one Scratch list.
    Array(ArrayElement),
}

/// The element types a Rake array can hold. Arrays do not nest, and they hold
/// only values that a Scratch list item can store directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrayElement {
    Int,
    Float,
    Bool,
    Text,
    Value,
    Enum(u32),
}

impl ArrayElement {
    fn from_type(ty: Type) -> Option<Self> {
        match ty {
            Type::Int => Some(Self::Int),
            Type::Float => Some(Self::Float),
            Type::Bool => Some(Self::Bool),
            Type::Text => Some(Self::Text),
            Type::ScratchValue => Some(Self::Value),
            Type::Enum(id) => Some(Self::Enum(id)),
            _ => None,
        }
    }

    fn ty(self) -> Type {
        match self {
            Self::Int => Type::Int,
            Self::Float => Type::Float,
            Self::Bool => Type::Bool,
            Self::Text => Type::Text,
            Self::Value => Type::ScratchValue,
            Self::Enum(id) => Type::Enum(id),
        }
    }
}

/// The built-in methods of Rake arrays. Indices are 0-based like `text[i]`;
/// the backend converts them to Scratch's 1-based list indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrayMethod {
    Push,
    Insert,
    RemoveAt,
    Clear,
    Length,
    Contains,
    IndexOf,
}

impl ArrayMethod {
    const ALL: [ArrayMethod; 7] = [
        Self::Push,
        Self::Insert,
        Self::RemoveAt,
        Self::Clear,
        Self::Length,
        Self::Contains,
        Self::IndexOf,
    ];

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|method| method.name() == name)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Push => "push",
            Self::Insert => "insert",
            Self::RemoveAt => "removeAt",
            Self::Clear => "clear",
            Self::Length => "length",
            Self::Contains => "contains",
            Self::IndexOf => "indexOf",
        }
    }

    /// Parameter names; `index` takes an `int`, `value` takes the element type.
    fn parameters(self) -> &'static [&'static str] {
        match self {
            Self::Push | Self::Contains | Self::IndexOf => &["value"],
            Self::Insert => &["index", "value"],
            Self::RemoveAt => &["index"],
            Self::Clear | Self::Length => &[],
        }
    }

    /// The result type, or `None` for methods used as statements.
    fn result(self) -> Option<Type> {
        match self {
            Self::Length | Self::IndexOf => Some(Type::Int),
            Self::Contains => Some(Type::Bool),
            Self::Push | Self::Insert | Self::RemoveAt | Self::Clear => None,
        }
    }

    fn mutates(self) -> bool {
        self.result().is_none()
    }

    fn signature(self) -> &'static str {
        match self {
            Self::Push => "push(value: T)",
            Self::Insert => "insert(index: int, value: T)",
            Self::RemoveAt => "removeAt(index: int)",
            Self::Clear => "clear()",
            Self::Length => "length() -> int",
            Self::Contains => "contains(value: T) -> bool",
            Self::IndexOf => "indexOf(value: T) -> int",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Push => "Append a value to the end of the array.",
            Self::Insert => "Insert a value before the 0-based index; length() appends.",
            Self::RemoveAt => "Remove the item at a 0-based index.",
            Self::Clear => "Remove every item.",
            Self::Length => "Return the number of items.",
            Self::Contains => "Return whether the array contains a value. Text compares like Scratch, ignoring case.",
            Self::IndexOf => "Return the 0-based index of the first matching value, or -1. Text compares like Scratch, ignoring case.",
        }
    }
}

/// Describes one Rake array method for editor tooling.
#[derive(Clone, Debug)]
pub struct ArrayMethodDescription {
    pub name: &'static str,
    pub signature: &'static str,
    pub description: &'static str,
    pub returns_value: bool,
}

pub fn array_method_descriptions() -> Vec<ArrayMethodDescription> {
    ArrayMethod::ALL
        .into_iter()
        .map(|method| ArrayMethodDescription {
            name: method.name(),
            signature: method.signature(),
            description: method.description(),
            returns_value: method.result().is_some(),
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Visibility {
    #[default]
    Public,
    Private,
}

impl Type {
    fn parse(path: &str, token: &Token) -> Result<Self, String> {
        match path {
            "int" => Ok(Self::Int),
            "float" => Ok(Self::Float),
            "bool" => Ok(Self::Bool),
            "text" => Ok(Self::Text),
            "Scratch.Generics.Value" => Ok(Self::ScratchValue),
            "Scratch.Generics.List" => Ok(Self::ScratchList),
            _ => Err(diagnostic(
                token,
                format!(
                    "unknown type {path:?}; expected int, float, bool, text, Scratch.Generics.Value, or Scratch.Generics.List",
                ),
            )),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Int => "int",
            Self::Float => "float",
            Self::Bool => "bool",
            Self::Text => "text",
            Self::Any => "value",
            Self::ScratchValue => "Scratch.Generics.Value",
            Self::ScratchList => "Scratch.Generics.List",
            Self::Class(_) => "class instance",
            Self::Enum(_) => "enum value",
            Self::Array(ArrayElement::Int) => "Array<int>",
            Self::Array(ArrayElement::Float) => "Array<float>",
            Self::Array(ArrayElement::Bool) => "Array<bool>",
            Self::Array(ArrayElement::Text) => "Array<text>",
            Self::Array(ArrayElement::Value) => "Array<Scratch.Generics.Value>",
            Self::Array(ArrayElement::Enum(_)) => "Array<enum value>",
        }
    }

    fn numeric(self) -> bool {
        matches!(self, Self::Int | Self::Float)
    }

    fn is_array(self) -> bool {
        matches!(self, Self::Array(_))
    }
}

fn builtin_type_path(path: &str) -> Option<Type> {
    match path {
        "Scratch.Generics.Value" => Some(Type::ScratchValue),
        "Scratch.Generics.List" => Some(Type::ScratchList),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StorageClass {
    Project,
    Target,
    ProjectList,
    ProcedureArgument,
    ObjectBinding,
}

#[derive(Clone, Debug)]
struct Symbol {
    source_name: String,
    scratch_name: String,
    ty: Type,
    mutable: bool,
    visibility: Visibility,
    id: String,
    semantic_id: String,
    argument_id: Option<String>,
    storage: StorageClass,
    /// Declared with the `sprite` prefix: module-scope, but owned by the sprite that
    /// runs the script instead of the Stage.
    sprite: bool,
    initial_value: Value,
}

#[derive(Clone, Debug)]
struct FieldDeclaration {
    token: Token,
    name: String,
    ty: Type,
    mutable: bool,
    visibility: Visibility,
    initializer: Expr,
}

#[derive(Clone, Debug)]
struct ClassInfo {
    name: String,
    id: u32,
    fields: Vec<FieldDeclaration>,
    methods: HashMap<String, FunctionInfo>,
}

#[derive(Clone, Debug)]
struct EnumVariantInfo {
    token: Token,
    name: String,
    value: i64,
}

#[derive(Clone, Debug)]
struct EnumInfo {
    name: String,
    id: u32,
    variants: HashMap<String, EnumVariantInfo>,
}

#[derive(Clone, Debug)]
struct ObjectInstance {
    class_id: u32,
    ordinal: u32,
    binding: Symbol,
    fields: HashMap<String, Symbol>,
    private_fields: std::collections::HashSet<String>,
    methods: HashMap<String, FunctionInfo>,
}

#[derive(Clone, Debug)]
struct FunctionArgument {
    name: String,
    id: String,
    ty: Type,
}

#[derive(Clone, Debug)]
struct FunctionInfo {
    name: String,
    warp: bool,
    symbol_id: String,
    signature: String,
    proccode: String,
    arguments: Vec<FunctionArgument>,
    return_type: Option<Type>,
    return_symbol: Option<Symbol>,
    completed_symbol: Option<Symbol>,
    visibility: Visibility,
    owner_class: Option<u32>,
    generated_method: bool,
    receiver_object: Option<String>,
}
