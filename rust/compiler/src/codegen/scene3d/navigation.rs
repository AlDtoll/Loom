use super::{Arg, ArgValue, Ast, Fields, Location, Modifier, Result, Value, error};
use crate::UnaryOp;

fn numbers(value: &Ast) -> Option<Vec<f64>> {
    let Ast::List(items) = value else { return None };
    items
        .iter()
        .map(|item| {
            match item {
                Ast::Literal(v) => v.as_double(),
                Ast::Unary(UnaryOp::Neg, expr) => match &**expr {
                    Ast::Literal(v) => v.as_double().map(|d| -d),
                    _ => None,
                },
                _ => None,
            }
            .filter(|n| n.is_finite())
        })
        .collect()
}

fn single(value: &Ast) -> bool {
    match value {
        Ast::Literal(v) => !matches!(v, Value::Null),
        Ast::Record(_) => true,
        Ast::Unary(UnaryOp::Neg, expr) => matches!(&**expr, Ast::Literal(_)),
        _ => false,
    }
}

fn shapes(label: &str, value: &Ast, loc: Location) -> Result<()> {
    let usage = || format!("NavGrid({label}:) is a list of shapes such as [[x, z, r]] or [[x, z, w, d]]");
    let Ast::List(items) = value else {
        return if single(value) { Err(error(usage(), Some(loc))) } else { Ok(()) };
    };
    for item in items {
        if let Some(n) = numbers(item) {
            if !(3..=5).contains(&n.len()) || n[2] <= 0.0 || n.get(3).is_some_and(|d| *d <= 0.0) {
                return Err(error(
                    format!(
                        "NavGrid({label}:) takes [x, z, r] circles, [x, z, w, d] boxes and [x, z, w, d, degrees] turned boxes with positive sizes"
                    ),
                    Some(loc),
                ));
            }
        } else if matches!(item, Ast::Literal(_)) && single(item) {
            return Err(error(format!("{}, not a list of numbers", usage()), Some(loc)));
        } else if let Ast::Record(fields) = item
            && fields.iter().any(|(key, _)| {
                !matches!(key.as_str(), "x" | "z" | "r" | "radius" | "w" | "width" | "d" | "depth" | "rot" | "rotation")
            })
        {
            return Err(error(
                format!("NavGrid({label}:) shapes are records of x, z and r, or x, z, w, d and rot"),
                Some(loc),
            ));
        }
    }
    Ok(())
}

pub(super) fn grid(args: &[Arg], modifiers: &[Modifier], at: Location) -> Result<(Fields, Option<Modifier>)> {
    const USAGE: &str = "NavGrid takes an id, then origin: [x, z], size: [w, d], cell:, blocked: and open:";
    let mut fields = Vec::new();
    let mut id = None;
    for (i, arg) in args.iter().enumerate() {
        let loc = arg.loc.unwrap_or(at);
        let ArgValue::Expr(e) = &arg.value else { return Err(error(USAGE, Some(loc))) };
        let label = arg.label.as_deref().unwrap_or(if i == 0 { "id" } else { "" });
        if fields.iter().any(|(k, _)| k == label) {
            return Err(error(USAGE, Some(loc)));
        }
        match label {
            "id" if id.is_none() => {
                id = Some(Modifier {
                    name: "id".to_owned(),
                    args: vec![Arg { label: None, loc: None, value: arg.value.clone() }],
                    loc,
                    views: None,
                });
                continue;
            }
            "cell" => {
                if let Ast::Literal(v) = e
                    && !v.as_double().is_some_and(|d| (0.05..=10.0).contains(&d))
                {
                    return Err(error("NavGrid(cell:) is 0.05…10 world units", Some(loc)));
                }
            }
            "size" => {
                if !numbers(e).map_or_else(|| !single(e), |n| n.len() == 2 && n.iter().all(|v| *v > 0.0)) {
                    return Err(error("NavGrid(size:) is [width, depth] in world units, both positive", Some(loc)));
                }
            }
            "origin" => {
                if !numbers(e).map_or_else(|| !single(e), |n| n.len() == 2) {
                    return Err(error("NavGrid(origin:) is the [x, z] corner with the smallest x and z", Some(loc)));
                }
            }
            "blocked" | "open" => shapes(label, e, loc)?,
            _ => return Err(error(USAGE, Some(loc))),
        }
        fields.push((label.to_owned(), e.clone()));
    }
    if !fields.iter().any(|(k, _)| k == "size") {
        return Err(error("NavGrid needs size: [width, depth]", Some(at)));
    }
    for m in modifiers {
        if m.name != "id" || id.is_some() {
            return Err(error("NavGrid takes only one .id(…)", Some(m.loc)));
        }
        id = Some(m.clone());
    }
    Ok((
        vec![("kind".to_owned(), Ast::Literal(Value::string("navgrid"))), ("navgrid".to_owned(), Ast::Record(fields))],
        id,
    ))
}
