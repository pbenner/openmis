//! Deterministic search rules; native/index/authorization scenarios remain separate.
use openmis_domain::search::{
    CompiledFilter, Direction, Error, Expression, Field, Kind, Multiplicity, Number, Operand,
    Operator, Predicate, Real, Record, Scalar, Schema, SortPlan, SortTerm, Value, ValueType,
};
use std::{cmp::Ordering, collections::BTreeMap};

fn schema() -> Schema {
    Schema::new(BTreeMap::from([
        ("SCORE".into(), ValueType::single(Kind::Integer)),
        ("REAL".into(), ValueType::single(Kind::Real)),
        ("TEXT".into(), ValueType::single(Kind::Text)),
        ("JSON".into(), ValueType::single(Kind::Json)),
        ("REFERENCE".into(), ValueType::single(Kind::Object)),
        ("DATE".into(), ValueType::single(Kind::Date)),
        ("TIME".into(), ValueType::single(Kind::Timestamp)),
        (
            "ARRAY".into(),
            ValueType::array(Kind::Integer, Multiplicity::OrderedArray),
        ),
        (
            "SET".into(),
            ValueType::array(Kind::Object, Multiplicity::UnorderedSet),
        ),
    ]))
    .unwrap()
}
fn integer(s: &str) -> Value {
    Value::Scalar(Scalar::Integer(Number::integer(s).unwrap()))
}
fn record(id: &str, values: &[(&str, Value)]) -> Record {
    Record::new(
        id.into(),
        "objects".into(),
        values
            .iter()
            .map(|(k, v)| (Field::Property((*k).into()), v.clone()))
            .collect(),
    )
    .unwrap()
}
fn expression(code: &str, operator: Operator, operand: Operand) -> Expression {
    Expression::Predicate(Predicate {
        field: Field::Property(code.into()),
        operator,
        operand,
    })
}
fn query(code: &str, op: Operator, operand: Operand) -> CompiledFilter {
    CompiledFilter::compile(expression(code, op, operand), &schema()).unwrap()
}

#[test]
fn numeric_comparison_never_rounds_through_machine_floating_point() {
    for (a, b, order) in [
        ("9007199254740993", "9007199254740992", Ordering::Greater),
        ("1.00000000000000000001", "1", Ordering::Greater),
        ("-1.00000000000000000001", "-1", Ordering::Less),
        ("1000e-3", "1.0", Ordering::Equal),
        ("-0", "0.000e999", Ordering::Equal),
        ("1e1000000", "9e999999", Ordering::Greater),
        ("1e-1000000", "9e-1000001", Ordering::Greater),
    ] {
        assert_eq!(
            Number::parse(a).unwrap().cmp(&Number::parse(b).unwrap()),
            order,
            "{a}/{b}"
        );
    }
    for invalid in [
        "",
        "+1",
        "01",
        "1.",
        ".5",
        "--1",
        "NaN",
        "1e",
        "1e99999999999999999999",
    ] {
        assert!(Number::parse(invalid).is_err(), "{invalid}");
    }
    assert!(Number::integer("1.0").is_err());
    assert!(Number::integer("1e2").is_err());
    assert_eq!(Real::parse("NaN").unwrap(), Real::parse("NaN").unwrap());
    assert!(Real::parse("NaN").unwrap() > Real::parse("Infinity").unwrap());
    assert!(Real::parse("-Infinity").unwrap() < Real::parse("-1e1000000").unwrap());
}

#[test]
fn absent_null_empty_and_json_null_have_distinct_predicate_results() {
    let rows = [
        record("absent", &[]),
        record("null", &[("TEXT", Value::Null)]),
        record(
            "empty",
            &[("TEXT", Value::Scalar(Scalar::Text(String::new())))],
        ),
    ];
    for (op, expected) in [
        (Operator::IsSet, [false, false, true]),
        (Operator::IsNull, [false, true, false]),
    ] {
        let q = query("TEXT", op, Operand::None);
        assert_eq!(rows.each_ref().map(|r| q.matches(r).unwrap()), expected);
    }
    for op in [Operator::Eq, Operator::Ne] {
        assert!(
            !query(
                "TEXT",
                op,
                Operand::One(Value::Scalar(Scalar::Text("x".into())))
            )
            .matches(&rows[0])
            .unwrap()
        );
    }
    let q = CompiledFilter::compile(
        Expression::Not(Box::new(expression(
            "TEXT",
            Operator::Eq,
            Operand::One(Value::Scalar(Scalar::Text("x".into()))),
        ))),
        &schema(),
    )
    .unwrap();
    assert!(q.matches(&rows[0]).unwrap());
    let r = record(
        "json",
        &[("JSON", Value::Scalar(Scalar::Json(serde_json::Value::Null)))],
    );
    assert!(
        !query("JSON", Operator::IsNull, Operand::None)
            .matches(&r)
            .unwrap()
    );
    assert!(
        query("JSON", Operator::IsSet, Operand::None)
            .matches(&r)
            .unwrap()
    );
}

#[test]
fn predicates_validate_types_and_operators_before_observing_records() {
    for (code, op, value, error) in [
        (
            "UNKNOWN",
            Operator::Eq,
            integer("1"),
            Error::UnknownProperty,
        ),
        ("TEXT", Operator::Eq, integer("1"), Error::WrongType),
        (
            "SCORE",
            Operator::Contains,
            integer("1"),
            Error::UnsupportedOperator,
        ),
        (
            "TEXT",
            Operator::Lt,
            Value::Scalar(Scalar::Text("x".into())),
            Error::UnsupportedOperator,
        ),
    ] {
        assert_eq!(
            CompiledFilter::compile(expression(code, op, Operand::One(value)), &schema())
                .unwrap_err(),
            error
        );
    }
    assert!(
        CompiledFilter::compile(
            expression("SCORE", Operator::In, Operand::Many(vec![])),
            &schema()
        )
        .is_err()
    );
    assert!(
        CompiledFilter::compile(
            expression("SCORE", Operator::IsNull, Operand::One(integer("1"))),
            &schema()
        )
        .is_err()
    );
    let q = query("SCORE", Operator::Eq, Operand::One(integer("1")));
    assert_eq!(
        q.matches(&record(
            "invalid",
            &[("SCORE", Value::Scalar(Scalar::Text("1".into())))]
        )),
        Err(Error::WrongType)
    );
}

#[test]
fn unicode_text_and_boolean_composition_follow_declared_semantics() {
    let r = record(
        "one",
        &[
            ("TEXT", Value::Scalar(Scalar::Text("Größe · 測定".into()))),
            ("SCORE", integer("3")),
        ],
    );
    assert!(
        query(
            "TEXT",
            Operator::Contains,
            Operand::One(Value::Scalar(Scalar::Text("測定".into())))
        )
        .matches(&r)
        .unwrap()
    );
    assert!(
        !query(
            "TEXT",
            Operator::StartsWith,
            Operand::One(Value::Scalar(Scalar::Text("größe".into())))
        )
        .matches(&r)
        .unwrap()
    );
    let filters = vec![
        expression("SCORE", Operator::Gt, Operand::One(integer("2"))),
        expression(
            "SCORE",
            Operator::In,
            Operand::Many(vec![integer("1"), integer("3")]),
        ),
    ];
    assert!(
        CompiledFilter::compile(Expression::All(filters.clone()), &schema())
            .unwrap()
            .matches(&r)
            .unwrap()
    );
    assert!(
        CompiledFilter::compile(Expression::Any(filters), &schema())
            .unwrap()
            .matches(&r)
            .unwrap()
    );
}

#[test]
fn ordered_arrays_and_unordered_sets_keep_their_declared_equality() {
    let a = Value::Array {
        element_kind: Kind::Integer,
        values: vec![Scalar::Integer(Number::integer("1").unwrap()), Scalar::Null],
    };
    let b = Value::Array {
        element_kind: Kind::Integer,
        values: vec![Scalar::Null, Scalar::Integer(Number::integer("1").unwrap())],
    };
    assert!(
        query("ARRAY", Operator::Eq, Operand::One(a.clone()))
            .matches(&record("a", &[("ARRAY", a.clone())]))
            .unwrap()
    );
    assert!(
        !query("ARRAY", Operator::Eq, Operand::One(a))
            .matches(&record("b", &[("ARRAY", b)]))
            .unwrap()
    );
    let a = Value::Array {
        element_kind: Kind::Object,
        values: vec![Scalar::Object("a".into()), Scalar::Object("b".into())],
    };
    let b = Value::Array {
        element_kind: Kind::Object,
        values: vec![Scalar::Object("b".into()), Scalar::Object("a".into())],
    };
    assert!(
        query("SET", Operator::Eq, Operand::One(a))
            .matches(&record("set", &[("SET", b)]))
            .unwrap()
    );
}

#[test]
fn json_equality_preserves_numeric_precision_without_treating_object_order_as_data() {
    let a = Value::Scalar(Scalar::Json(
        serde_json::from_str(r#"{"large":9007199254740993,"number":1.0}"#).unwrap(),
    ));
    let b = Value::Scalar(Scalar::Json(
        serde_json::from_str(r#"{"number":1,"large":9007199254740993}"#).unwrap(),
    ));
    let c = Value::Scalar(Scalar::Json(
        serde_json::from_str(r#"{"number":1,"large":9007199254740992}"#).unwrap(),
    ));
    let q = query("JSON", Operator::Eq, Operand::One(a));
    assert!(q.matches(&record("b", &[("JSON", b)])).unwrap());
    assert!(!q.matches(&record("c", &[("JSON", c)])).unwrap());
}

#[test]
fn expression_limits_are_enforced_even_for_direct_domain_callers() {
    let p = expression("SCORE", Operator::IsSet, Operand::None);
    let mut deep = p.clone();
    for _ in 1..8 {
        deep = Expression::Not(Box::new(deep));
    }
    assert!(CompiledFilter::compile(deep.clone(), &schema()).is_ok());
    assert_eq!(
        CompiledFilter::compile(Expression::Not(Box::new(deep)), &schema()).unwrap_err(),
        Error::TooDeep
    );
    assert!(CompiledFilter::compile(Expression::All(vec![p.clone(); 63]), &schema()).is_ok());
    assert_eq!(
        CompiledFilter::compile(Expression::All(vec![p; 64]), &schema()).unwrap_err(),
        Error::TooManyNodes
    );
    assert!(CompiledFilter::compile(Expression::Any(vec![]), &schema()).is_err());
}

#[test]
fn sorting_and_keyset_comparison_use_exact_values_and_an_id_tie_breaker() {
    let sort = SortPlan::compile(
        vec![SortTerm {
            field: Field::Property("SCORE".into()),
            direction: Direction::Asc,
        }],
        &schema(),
    )
    .unwrap();
    let mut rows = [
        record("b", &[("SCORE", integer("9007199254740993"))]),
        record("c", &[("SCORE", integer("9007199254740992"))]),
        record("a", &[("SCORE", integer("9007199254740993"))]),
    ];
    rows.sort_by(|a, b| sort.compare(a, b).unwrap());
    assert_eq!(
        rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["c", "a", "b"]
    );
    let checkpoint = sort.key(&rows[1]).unwrap();
    assert_eq!(
        sort.compare_key(&sort.key(&rows[2]).unwrap(), &checkpoint)
            .unwrap(),
        Ordering::Greater
    );
    let decoded = serde_json::from_str(&serde_json::to_string(&checkpoint).unwrap()).unwrap();
    assert_eq!(
        sort.compare_key(&checkpoint, &decoded).unwrap(),
        Ordering::Equal
    );
    let descending = SortPlan::compile(
        vec![SortTerm {
            field: Field::Property("SCORE".into()),
            direction: Direction::Desc,
        }],
        &schema(),
    )
    .unwrap();
    rows.sort_by(|a, b| descending.compare(a, b).unwrap());
    assert_eq!(
        rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
    for unsupported in ["ARRAY", "SET", "JSON", "REFERENCE"] {
        assert!(
            SortPlan::compile(
                vec![SortTerm {
                    field: Field::Property(unsupported.into()),
                    direction: Direction::Asc
                }],
                &schema()
            )
            .is_err()
        );
    }
}

#[test]
fn decimal_order_agrees_with_an_independent_bounded_integer_oracle() {
    for a in [-9999_i128, -1, 0, 1, 12345] {
        for b in [-9999_i128, -1, 0, 1, 12345] {
            for ae in -4_i32..=4 {
                for be in -4_i32..=4 {
                    let left = Number::parse(&format!("{a}e{ae}")).unwrap();
                    let right = Number::parse(&format!("{b}e{be}")).unwrap();
                    let exact_left = a * 10_i128.pow((ae + 4) as u32);
                    let exact_right = b * 10_i128.pow((be + 4) as u32);
                    assert_eq!(left.cmp(&right), exact_left.cmp(&exact_right));
                    let definition = ValueType::single(Kind::Real);
                    let left_key = definition
                        .order_key(Some(&Value::Scalar(Scalar::Real(Real::Finite(left)))))
                        .unwrap();
                    let right_key = definition
                        .order_key(Some(&Value::Scalar(Scalar::Real(Real::Finite(right)))))
                        .unwrap();
                    assert_eq!(left_key.cmp(&right_key), exact_left.cmp(&exact_right));
                }
            }
        }
    }
    let prefix = "9".repeat(9000);
    assert!(
        Number::parse(&format!("{prefix}1")).unwrap()
            < Number::parse(&format!("{prefix}2")).unwrap()
    );
    assert_eq!(
        Number::parse("18446744073709551615").unwrap().as_u64(),
        Some(u64::MAX)
    );
    assert_eq!(
        Number::parse("18446744073709551616").unwrap().as_u64(),
        None
    );
    assert_eq!(Number::parse("2.00").unwrap().as_u64(), Some(2));
}

#[test]
fn sorting_retains_missing_null_and_kind_disambiguation_in_checkpoints() {
    let plan = SortPlan::compile(
        vec![SortTerm {
            field: Field::Property("SCORE".into()),
            direction: Direction::Asc,
        }],
        &schema(),
    )
    .unwrap();
    let mut rows = [
        record("value", &[("SCORE", integer("0"))]),
        record("null", &[("SCORE", Value::Null)]),
        record("absent", &[]),
    ];
    rows.sort_by(|a, b| plan.compare(a, b).unwrap());
    assert_eq!(
        rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["absent", "null", "value"]
    );
    for row in &rows {
        let key = plan.key(row).unwrap();
        let restored = serde_json::from_str(&serde_json::to_string(&key).unwrap()).unwrap();
        assert_eq!(plan.compare_key(&key, &restored).unwrap(), Ordering::Equal);
    }
    let first = record("same", &[]);
    let other = Record::new("same".into(), "spaces".into(), BTreeMap::new()).unwrap();
    assert_eq!(plan.compare(&first, &other).unwrap(), Ordering::Less);
    let mut invalid = serde_json::to_value(plan.key(&first).unwrap()).unwrap();
    invalid["id"] = serde_json::json!("changed");
    assert!(
        plan.validate_key(&serde_json::from_value(invalid).unwrap())
            .is_err()
    );
}
