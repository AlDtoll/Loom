use super::Issue;
use crate::{
    Value as LoomValue,
    cost::Site,
    repair::{Edit, Fix},
};
use loom_compiler::{
    Document, Node, NodeKind, PropKey, PropValue,
    syntax::{Modifier, View},
};
use std::path::Path;

pub(super) fn collect(
    file: &Path,
    source: &str,
    doc: &Document,
    issues: &mut Vec<Issue>,
) -> Vec<Option<Site>> {
    let mut sites = vec![None; doc.nodes.len()];
    let Ok(ast) = loom_compiler::parse(source) else {
        return sites;
    };
    let mut pending = Vec::new();
    let roots: Vec<_> = ast
        .roots
        .iter()
        .filter(|v| !matches!(v, View::Local(..)))
        .collect();
    if roots.len() == 1 {
        pending.push((roots[0], doc.root, true))
    } else if let Some(node) = doc.nodes.get(doc.root as usize)
        && node.children.len() == roots.len()
    {
        pending.extend(
            roots
                .into_iter()
                .zip(&node.children)
                .map(|(v, &i)| (v, i, true)),
        )
    }
    let filename = file.file_name().unwrap_or_default().to_string_lossy();
    while let Some((view, index, visible)) = pending.pop() {
        let Some(node) = doc.nodes.get(index as usize) else {
            continue;
        };
        let View::Call {
            name,
            loc,
            modifiers,
            children,
            ..
        } = view
        else {
            continue;
        };
        if NodeKind::named(name) != Some(node.kind) || ast.components.contains_key(name) {
            continue;
        }
        sites[index as usize] = Some(Site {
            file: filename.to_string(),
            line: loc.line,
            column: loc.column,
        });
        if visible
            && let Some(m) = modifiers.iter().rev().find(|m| m.name == "keyframes")
            && let Some(issue) = timeline(file, node, m)
        {
            issues.push(issue)
        }
        if let Some(children) = children {
            let mut children = children
                .iter()
                .filter(|v| !matches!(v, View::Local(..)))
                .collect::<Vec<_>>();
            if children.len() != node.children.len() {
                continue;
            }
            let visible = visible
                && !node.props.iter().any(|p| {
                    matches!(
                        p.key,
                        PropKey::Hidden | PropKey::Keyframes | PropKey::Opacity
                    )
                });
            for &idx in node.children.iter().rev() {
                pending.push((children.pop().unwrap(), idx, visible))
            }
        }
    }
    sites
}

fn property(node: &Node, key: PropKey) -> Option<&PropValue> {
    node.props
        .iter()
        .rev()
        .find(|p| p.key == key)
        .map(|p| &p.value)
}
fn own(node: &Node, key: PropKey, rest: f64) -> Option<f64> {
    match property(node, key) {
        None => Some(rest),
        Some(PropValue::Constant(v)) => v.as_finite_double(),
        _ => None,
    }
}

fn timeline(file: &Path, node: &Node, modifier: &Modifier) -> Option<Issue> {
    use PropKey::*;
    if node.children.is_empty()
        && matches!(
            node.kind,
            NodeKind::Spacer
                | NodeKind::Vstack
                | NodeKind::Hstack
                | NodeKind::Zstack
                | NodeKind::Group
        )
        && !node.props.iter().any(|p| {
            matches!(
                p.key,
                Background
                    | Gradient
                    | Backdrop
                    | BorderColor
                    | BorderWidth
                    | Shader
                    | Shadow
                    | ShadowStyle
                    | Particles
                    | Mask
            )
        })
    {
        return None;
    }
    if property(node, Scrub).is_some()
        || property(node, Transform).is_some()
        || property(node, Hidden)
            .is_some_and(|p| !matches!(p,PropValue::Constant(v) if !v.is_truthy()))
    {
        return None;
    }
    let PropValue::Constant(LoomValue::Record(fields)) = property(node, Keyframes)? else {
        return None;
    };
    if fields.iter().any(|(name, _)| {
        matches!(
            name.as_ref(),
            "sampled"
                | "timeline"
                | "phase"
                | "offset"
                | "settle"
                | "matrix"
                | "fall"
                | "copies"
                | "scaleX"
                | "scaleY"
        )
    }) {
        return None;
    }
    if let Some(v) = fields.get("repeat")
        && v.is_truthy()
        && (matches!(v, LoomValue::Bool(_))
            || !v.as_finite_double().is_some_and(|n| n.fract() == 0.))
    {
        return None;
    }
    let backwards = fields.get("autoreverse").is_some_and(LoomValue::is_truthy);
    let opacity = own(node, Opacity, 1.)?;
    let mut message = None;
    let mut edits = String::new();
    let mut certain = true;
    let number = |v: f64| LoomValue::Double((v * 1000.).round() / 1000.).text();
    for (track, key, rest, tolerance) in [
        ("opacity", Opacity, 1., 0.02),
        ("scale", Scale, 1., 0.02),
        ("x", OffsetX, 0., 1.),
        ("y", OffsetY, 0., 1.),
        ("rotation", Rotation, 0., 1.),
        ("blur", Blur, 0., 1.),
    ] {
        if opacity <= 0. && key != Opacity
            || key == Scale
                && (property(node, ScaleX).is_some() || property(node, ScaleY).is_some())
        {
            continue;
        }
        let Some(values) = fields
            .get(track)
            .and_then(LoomValue::as_list)
            .filter(|list| list.len() >= 2)
        else {
            continue;
        };
        let v = if backwards {
            values.first()?
        } else {
            values.last()?
        };
        if matches!(v, LoomValue::Bool(_)) {
            continue;
        }
        let Some(end) = v.as_finite_double() else {
            continue;
        };
        let Some(own) = own(node, key, rest) else {
            continue;
        };
        let delta = match key {
            Opacity => end.clamp(0., 1.) - own.clamp(0., 1.),
            Rotation => (end - own + 180.).rem_euclid(360.) - 180.,
            _ => end - own,
        };
        if delta.abs() <= tolerance {
            continue;
        }
        let apply = |value: f64| {
            if matches!(key, OffsetX | OffsetY) {
                format!(".offset({track}: {})", number(value))
            } else {
                format!(".{track}({})", number(value))
            }
        };
        if message.is_none() {
            let vanished = key == Opacity && end <= tolerance;
            let seen = if vanished {
                "the view is visible again as soon as they end"
            } else {
                "the view jumps as soon as they end"
            };
            let other = if vanished {
                String::new()
            } else {
                format!(" or end them at {}", number(own))
            };
            message = Some(format!(
                "these keyframes end at {track} {}, but the view itself has {track} {}, so {seen}. Add {} to the view (the keyframes play as before){other} (loom docs specialised)",
                number(end),
                number(own),
                apply(end)
            ));
        }
        certain &= property(node, key).is_none()
            && (!matches!(key, OffsetX | OffsetY)
                || property(node, OffsetX).is_none() && property(node, OffsetY).is_none());
        edits.push_str(&apply(if key == Opacity {
            end.clamp(0., 1.)
        } else {
            end
        }));
    }
    let mut issue = Issue::new(file, "warning", message?);
    issue.line = Some(modifier.loc.line);
    issue.column = Some(modifier.loc.column);
    if certain {
        issue.fix = Some(Fix(vec![Edit {
            offset: modifier.loc.offset as usize,
            old: "keyframes".into(),
            new: format!("{}.keyframes", edits.trim_start_matches('.')),
        }]))
    }
    Some(issue)
}
