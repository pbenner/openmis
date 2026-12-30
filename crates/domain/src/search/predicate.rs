use super::{Error, Field, Record, Schema, Value, ValueType, identity};
use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    Eq,
    Ne,
    In,
    Lt,
    Lte,
    Gt,
    Gte,
    Contains,
    StartsWith,
    IsSet,
    IsNull,
}
#[derive(Debug, Clone)]
pub enum Operand {
    None,
    One(Value),
    Many(Vec<Value>),
}
#[derive(Debug, Clone)]
pub struct Predicate {
    pub field: Field,
    pub operator: Operator,
    pub operand: Operand,
}
#[derive(Debug, Clone)]
pub enum Expression {
    Predicate(Predicate),
    All(Vec<Expression>),
    Any(Vec<Expression>),
    Not(Box<Expression>),
}

#[derive(Debug, Clone)]
pub struct CompiledFilter(Node);
pub use ValidatedExpression as Node;
#[derive(Debug, Clone)]
pub enum ValidatedExpression {
    Predicate(Predicate, ValueType),
    All(Vec<Node>),
    Any(Vec<Node>),
    Not(Box<Node>),
}
impl CompiledFilter {
    /// Read-only access for conservative index planning. Public matches always
    /// re-evaluate the canonical, permission-redacted record.
    pub fn root(&self) -> &ValidatedExpression {
        &self.0
    }
    pub fn compile(expression: Expression, schema: &Schema) -> Result<Self, Error> {
        Ok(Self(compile(expression, schema, 1, &mut 0)?))
    }
    pub fn matches(&self, record: &Record) -> Result<bool, Error> {
        if !identity(&record.id, 1024) || !identity(&record.kind, 64) {
            return Err(Error::InvalidRecord);
        }
        evaluate(&self.0, record)
    }
}
fn compile(
    expression: Expression,
    schema: &Schema,
    depth: usize,
    count: &mut usize,
) -> Result<Node, Error> {
    if depth > 8 {
        return Err(Error::TooDeep);
    }
    *count += 1;
    if *count > 64 {
        return Err(Error::TooManyNodes);
    }
    Ok(match expression {
        Expression::Predicate(p) => {
            let definition = schema.definition(&p.field)?;
            validate(&p, &definition)?;
            Node::Predicate(p, definition)
        }
        Expression::All(items) => Node::All(children(items, schema, depth, count)?),
        Expression::Any(items) => Node::Any(children(items, schema, depth, count)?),
        Expression::Not(child) => Node::Not(Box::new(compile(*child, schema, depth + 1, count)?)),
    })
}
fn children(
    items: Vec<Expression>,
    schema: &Schema,
    depth: usize,
    count: &mut usize,
) -> Result<Vec<Node>, Error> {
    if items.is_empty() {
        return Err(Error::InvalidExpression);
    }
    items
        .into_iter()
        .map(|item| compile(item, schema, depth + 1, count))
        .collect()
}
fn validate(p: &Predicate, definition: &ValueType) -> Result<(), Error> {
    use Operator::*;
    match p.operator {
        Lt | Lte | Gt | Gte if !definition.ordered_predicate() => {
            return Err(Error::UnsupportedOperator);
        }
        Contains | StartsWith if !definition.textual() => return Err(Error::UnsupportedOperator),
        _ => {}
    }
    let values = match (p.operator, &p.operand) {
        (IsSet | IsNull, Operand::None) => return Ok(()),
        (In, Operand::Many(v)) if !v.is_empty() && v.len() <= 200 => v.as_slice(),
        (Eq | Ne | Lt | Lte | Gt | Gte | Contains | StartsWith, Operand::One(v)) => {
            std::slice::from_ref(v)
        }
        _ => return Err(Error::InvalidExpression),
    };
    for value in values {
        if *value == Value::Null {
            return Err(Error::WrongType);
        }
        definition.validate(value)?;
    }
    Ok(())
}
fn evaluate(node: &Node, record: &Record) -> Result<bool, Error> {
    Ok(match node {
        Node::Predicate(p, definition) => predicate(p, definition, record)?,
        Node::Not(child) => !evaluate(child, record)?,
        Node::All(children) => {
            for child in children {
                if !evaluate(child, record)? {
                    return Ok(false);
                }
            }
            true
        }
        Node::Any(children) => {
            for child in children {
                if evaluate(child, record)? {
                    return Ok(true);
                }
            }
            false
        }
    })
}
fn predicate(p: &Predicate, definition: &ValueType, record: &Record) -> Result<bool, Error> {
    use Operator::*;
    let Some(value) = record.value(&p.field) else {
        return Ok(false);
    };
    definition.validate(&value)?;
    if *value == Value::Null {
        return Ok(p.operator == IsNull);
    }
    match (p.operator, &p.operand) {
        (IsNull, _) => Ok(false),
        (IsSet, _) => Ok(true),
        (In, Operand::Many(choices)) => {
            for choice in choices {
                if definition.equal(&value, choice)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        (Eq | Ne, Operand::One(other)) => {
            Ok(definition.equal(&value, other)? == (p.operator == Eq))
        }
        (Contains | StartsWith, Operand::One(Value::Scalar(other))) => {
            let Value::Scalar(actual) = value.as_ref() else {
                return Err(Error::WrongType);
            };
            let a = actual.text().ok_or(Error::WrongType)?;
            let b = other.text().ok_or(Error::WrongType)?;
            Ok(if p.operator == Contains {
                a.contains(b)
            } else {
                a.starts_with(b)
            })
        }
        (Lt | Lte | Gt | Gte, Operand::One(Value::Scalar(other))) => {
            let Value::Scalar(actual) = value.as_ref() else {
                return Err(Error::WrongType);
            };
            let order = actual.compare(other)?;
            Ok(match p.operator {
                Lt => order == Ordering::Less,
                Lte => order != Ordering::Greater,
                Gt => order == Ordering::Greater,
                Gte => order != Ordering::Less,
                _ => unreachable!(),
            })
        }
        _ => Err(Error::InvalidExpression),
    }
}
