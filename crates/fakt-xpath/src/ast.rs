//! Syntax tree of a parsed XPath 2.0 expression.

use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Child,
    Descendant,
    Attribute,
    SelfAxis,
    DescendantOrSelf,
    FollowingSibling,
    Following,
    Parent,
    Ancestor,
    PrecedingSibling,
    Preceding,
    AncestorOrSelf,
}

impl Axis {
    pub fn is_reverse(self) -> bool {
        matches!(self, Axis::Parent | Axis::Ancestor | Axis::PrecedingSibling | Axis::Preceding | Axis::AncestorOrSelf)
    }
}

/// A name test with namespaces already resolved. `None` is a wildcard.
#[derive(Debug, Clone, PartialEq)]
pub struct NameTest {
    pub ns: Option<Rc<str>>,
    pub local: Option<Rc<str>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NodeTest {
    Name(NameTest),
    AnyNode,
    Text,
    Comment,
    Pi(Option<Rc<str>>),
    Element(Option<NameTest>),
    Attribute(Option<NameTest>),
    Document,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArithOp {
    Add,
    Sub,
    Mul,
    Div,
    IDiv,
    Mod,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtomicType {
    String,
    UntypedAtomic,
    Boolean,
    Decimal,
    Integer,
    /// A type derived from it, by its least and greatest values.
    IntegerWithin(Option<i64>, Option<i64>),
    Double,
    Float,
    Date,
    /// Only for `castable as`: there are no values of it.
    Time,
    AnyAtomic,
}

impl AtomicType {
    /// The integer type of XML Schema with that name.
    pub fn integer(name: &str) -> Option<Self> {
        Some(match name {
            "integer" => Self::Integer,
            "nonNegativeInteger" => Self::IntegerWithin(Some(0), None),
            "positiveInteger" => Self::IntegerWithin(Some(1), None),
            "long" => Self::IntegerWithin(Some(i64::MIN), Some(i64::MAX)),
            "int" => Self::IntegerWithin(Some(i32::MIN.into()), Some(i32::MAX.into())),
            "short" => Self::IntegerWithin(Some(i16::MIN.into()), Some(i16::MAX.into())),
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Occurrence {
    One,
    Optional,
    ZeroOrMore,
    OneOrMore,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemType {
    Atomic(AtomicType),
    Node(NodeTest),
    Item,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SequenceType {
    pub item: Option<ItemType>, // None = empty-sequence()
    pub occ: Occurrence,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Axis { axis: Axis, test: NodeTest, preds: Vec<Expr> },
    Filter { primary: Box<Expr>, preds: Vec<Expr> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathStart {
    Relative,
    Root,
    RootDescendants,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Str(Rc<str>),
    Int(num_bigint::BigInt),
    Dec(crate::decimal::Decimal),
    Dbl(f64),
    Var(Rc<str>),
    ContextItem,
    Seq(Vec<Expr>),
    Range(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    General(CompOp, Box<Expr>, Box<Expr>),
    Value(CompOp, Box<Expr>, Box<Expr>),
    NodeIs(Box<Expr>, Box<Expr>),
    NodeBefore(Box<Expr>, Box<Expr>),
    NodeAfter(Box<Expr>, Box<Expr>),
    Arith(ArithOp, Box<Expr>, Box<Expr>),
    Neg(Box<Expr>),
    Union(Box<Expr>, Box<Expr>),
    Intersect(Box<Expr>, Box<Expr>),
    Except(Box<Expr>, Box<Expr>),
    InstanceOf(Box<Expr>, SequenceType),
    Treat(Box<Expr>, SequenceType),
    Castable(Box<Expr>, AtomicType, bool),
    Cast(Box<Expr>, AtomicType, bool),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    For(Vec<(Rc<str>, Expr)>, Box<Expr>),
    Quantified { every: bool, bindings: Vec<(Rc<str>, Expr)>, test: Box<Expr> },
    Path(PathStart, Vec<Step>),
    Call { ns: Rc<str>, local: Rc<str>, args: Vec<Expr> },
}
