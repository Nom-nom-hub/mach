use std::fmt;

/// Static types in Mach v0.2.
#[derive(Clone, Debug, PartialEq)]
pub enum Type {
    Int,
    Float,
    Bool,
    Str,
    List(Box<Type>),
    /// Map with str keys and one value type: `{str: T}`.
    Map(Box<Type>, Box<Type>),
    /// A parsed json value: null, bool, number, string, array or object.
    Json,
    Void,
    /// Used only inside the type checker while a list literal is being inferred.
    Unknown,
    /// Used only inside the type checker to suppress follow-up errors.
    Error,
}

impl Type {
    pub fn list_of(t: Type) -> Type {
        Type::List(Box::new(t))
    }

    /// A type that a json value can be converted to or from.
    pub fn is_json_compatible(&self) -> bool {
        match self {
            Type::Int | Type::Float | Type::Bool | Type::Str | Type::Json => true,
            Type::List(t) => t.is_json_compatible(),
            Type::Map(k, v) => **k == Type::Str && v.is_json_compatible(),
            _ => false,
        }
    }

    /// Can a value of type `self` be used where `to` is expected?
    pub fn assignable_to(&self, to: &Type) -> bool {
        if self == to {
            return true;
        }
        if matches!((self, to), (Type::Int, Type::Float)) {
            return true;
        }
        // json converts automatically to and from concrete JSON-compatible types.
        if *self == Type::Json && to.is_json_compatible() {
            return true;
        }
        if *to == Type::Json && self.is_json_compatible() {
            return true;
        }
        false
    }

    /// The common numeric type of two numeric types.
    pub fn promote(a: &Type, b: &Type) -> Option<Type> {
        match (a, b) {
            (Type::Int, Type::Int) => Some(Type::Int),
            (Type::Float, Type::Float) => Some(Type::Float),
            (Type::Int, Type::Float) | (Type::Float, Type::Int) => Some(Type::Float),
            _ => None,
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Int => write!(f, "int"),
            Type::Float => write!(f, "float"),
            Type::Bool => write!(f, "bool"),
            Type::Str => write!(f, "str"),
            Type::List(t) => write!(f, "[{}]", t),
            Type::Map(k, v) => write!(f, "{{{}: {}}}", k, v),
            Type::Json => write!(f, "json"),
            Type::Void => write!(f, "void"),
            Type::Unknown => write!(f, "?"),
            Type::Error => write!(f, "<error>"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Program {
    pub functions: Vec<Func>,
    /// Top-level statements. They run as the body of `main`.
    pub main: Block,
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    pub params: Vec<(String, Type)>,
    pub ret: Type,
    pub body: Block,
    pub line: usize,
}

pub type Block = Vec<Stmt>;

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub line: usize,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let {
        name: String,
        ann: Option<Type>,
        expr: Expr,
    },
    Assign {
        name: String,
        expr: Expr,
    },
    /// `name[index] = value`, for lists, maps and json values.
    AssignIndex {
        name: String,
        index: Expr,
        value: Expr,
    },
    If {
        cond: Expr,
        then: Block,
        elifs: Vec<(Expr, Block)>,
        else_: Option<Block>,
    },
    While {
        cond: Expr,
        body: Block,
    },
    For {
        var: String,
        iter: Expr,
        body: Block,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    Expr(Expr),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    In,
}

impl BinOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "and",
            BinOp::Or => "or",
            BinOp::In => "in",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub line: usize,
    /// Filled in by the type checker.
    pub ty: Type,
}

impl Expr {
    pub fn new(kind: ExprKind, line: usize) -> Expr {
        Expr {
            kind,
            line,
            ty: Type::Unknown,
        }
    }
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Var(String),
    List(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Unary {
        op: UnOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Call {
        name: String,
        args: Vec<Expr>,
    },
    Index {
        target: Box<Expr>,
        index: Box<Expr>,
    },
}
