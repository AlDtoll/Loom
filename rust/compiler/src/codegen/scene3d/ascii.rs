use super::{Arg, ArgValue, Ast, Fields, Modifier, Result, Value, error, set_field, sorted};

const OPTIONS: &[&str] = &[
    "cell",
    "ramp",
    "edges",
    "edgeGlyphs",
    "water",
    "grass",
    "stars",
    "palette",
    "hueShift",
    "fog",
    "fogColor",
    "background",
    "horizon",
    "shade",
    "exposure",
    "edgeThreshold",
    "glow",
    "vignette",
    "animate",
    "bold",
    "quiet",
    "outline",
    "focus",
    "groundDim",
    "aerial",
    "aerialRange",
    "crisp",
    "levels",
];

pub(crate) fn scene_ascii(m: &Modifier) -> Result<Ast> {
    let mut fields = Vec::new();
    let loc = Some(m.loc);
    for (i, arg) in m.args.iter().enumerate() {
        let ArgValue::Expr(e) = &arg.value else { return Err(error(".ascii takes values", loc)) };
        let Some(label) = arg.label.as_deref() else {
            if i != 0 {
                return Err(error(
                    format!(
                        ".ascii takes an optional on/off value first, then labelled options ({})",
                        sorted(OPTIONS).join(", ")
                    ),
                    loc,
                ));
            }
            fields.push(("enabled".to_owned(), e.clone()));
            continue;
        };
        if !OPTIONS.contains(&label) || fields.iter().any(|(k, _)| k == label) {
            return Err(error(format!("unknown .ascii argument {label} ({})", sorted(OPTIONS).join(", ")), loc));
        }
        match (label, e) {
            ("cell", Ast::List(items)) => {
                if items.len() != 2 {
                    return Err(error(".ascii(cell:) is [width, height] in points", loc));
                }
                for (value, range) in items.iter().zip([4.0..=32.0, 6.0..=48.0]) {
                    if let Ast::Literal(v) = value
                        && let Some(n) = v.as_double()
                        && !range.contains(&n)
                    {
                        return Err(error(".ascii(cell:) sides are 4…32 wide and 6…48 tall points", loc));
                    }
                }
            }
            ("ramp" | "water" | "grass", Ast::Literal(Value::String(ramp))) => {
                let max = if label == "ramp" { 24 } else { 8 };
                if ramp.is_empty() || crate::text::count(ramp) > max {
                    return Err(error(format!(".ascii({label}:) is 1…{max} glyphs from darkest to brightest"), loc));
                }
            }
            ("edgeGlyphs", Ast::Literal(Value::String(glyphs))) if crate::text::count(glyphs) != 4 => {
                return Err(error(
                    ".ascii(edgeGlyphs:) is 4 glyphs: vertical, rising, horizontal, falling (\"|/-\\\\\")",
                    loc,
                ));
            }
            ("palette", Ast::List(colors)) if colors.len() > 16 => {
                return Err(error(".ascii(palette:) takes at most 16 colours", loc));
            }
            ("fog" | "aerialRange", Ast::List(items)) if items.len() != 2 => {
                return Err(error(format!(".ascii({label}:) is [near, far] in world units"), loc));
            }
            _ => {}
        }
        fields.push((label.to_owned(), e.clone()));
    }
    Ok(Ast::Record(fields))
}

pub(super) fn node_ascii(m: &Modifier, fields: &mut Fields) -> Result<()> {
    let loc = Some(m.loc);
    let mut args = m.args.as_slice();
    while let [rest @ .., Arg { label: Some(label), value: ArgValue::Expr(value), .. }] = args {
        let key = match label.as_str() {
            "exposure" => "asciiExposure",
            "detail" => "asciiDetail",
            "edges" => "asciiEdges",
            "fill" => "asciiFill",
            "tint" => "asciiTint",
            "tintMix" => "asciiTintMix",
            _ => break,
        };
        if let Ast::Literal(v) = value
            && let Some(n) = v.as_double()
        {
            let expected = match label.as_str() {
                "exposure" if !(0.25..=2.0).contains(&n) => Some("0.25…2"),
                "detail" if ![1.0, 2.0, 3.0, 4.0].contains(&n) => Some("1, 2, 3 or 4 (cells split 2, 3 or 4 ways)"),
                "fill" | "tintMix" if !(0.0..=1.0).contains(&n) => Some("0…1"),
                _ => None,
            };
            if let Some(range) = expected {
                return Err(error(format!(".ascii({label}:) on a 3D node is {range}"), loc));
            }
        }
        set_field(key, value.clone(), fields);
        args = rest;
    }
    if args.is_empty() && !m.args.is_empty() {
        return Ok(());
    }
    const STYLES: &[&str] = &["foliage", "glow", "grass", "hero", "plain", "standard", "water"];
    let usage = || format!(".ascii on a 3D node takes one style: .{}", STYLES.join(", ."));
    let [Arg { label: None, value: ArgValue::Expr(value), .. }] = args else {
        return Err(error(format!("{}, then an optional exposure:", usage()), loc));
    };
    let style = match value {
        Ast::EnumCase(name) if STYLES.contains(&name.as_str()) => Ast::Literal(Value::string(name)),
        Ast::EnumCase(_) => return Err(error(usage(), loc)),
        _ => value.clone(),
    };
    set_field("ascii", style, fields);
    Ok(())
}
