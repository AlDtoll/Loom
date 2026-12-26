use super::{Codegen, Result, Scope, error};
use crate::syntax::{Arg, ArgValue, Expr as Ast, Location};
use crate::{Prop, PropKey, Trust, Value};

const BUILTINS: &[&str] = &[
    "atlas",
    "aurora",
    "blob",
    "glow",
    "gradient",
    "grayscale",
    "identity",
    "meshGradient",
    "mosaic",
    "noise",
    "pixellate",
    "quad",
    "ripple",
    "scatter",
    "shimmer",
    "tint",
    "wave",
];
const CLOCK: &[&str] =
    &["speed", "boost", "boostDuration", "boostCurve", "key", "name", "since", "from", "to", "duration", "curve"];

impl Codegen<'_> {
    fn check_shader_passes(&self, value: &Ast, loc: Location) -> Result<()> {
        let Ast::List(items) = value else {
            return Ok(());
        };
        let fail = |s: &str| error(s, Some(loc));
        if items.len() > 8 {
            return Err(fail("shader takes at most 8 passes"));
        }
        for item in items {
            let Ast::Record(fields) = item else { continue };
            let (mut blur, mut shader, mut edge, mut args, mut pointer) = (false, false, false, false, false);
            for (key, value) in fields {
                match key.as_str() {
                    "blur" | "scale" => {
                        blur |= key == "blur";
                        if matches!(value, Ast::List(v) if v.len()!=2) {
                            return Err(fail(&format!("a pass {key} is one number or [x, y]")));
                        }
                    }
                    "shader" => shader = true,
                    "edge" => {
                        edge = true;
                        if matches!(value,Ast::Literal(Value::String(mode)) if !matches!(&**mode,"clear"|"extend")) {
                            return Err(fail("a blur edge is \"clear\" or \"extend\""));
                        }
                    }
                    "within" => {
                        edge = true;
                        if matches!(value,Ast::List(items) if items.len()!=4) {
                            return Err(fail("a blur within is [x, y, width, height] in points"));
                        }
                    }
                    "linear" => {
                        edge = true;
                        if matches!(value,Ast::Literal(v) if !matches!(v,Value::Bool(_))) {
                            return Err(fail("a blur linear is true or false"));
                        }
                    }
                    "args" => args |= matches!(value, Ast::List(_)),
                    "pointer" => {
                        pointer = true;
                        if matches!(value,Ast::Literal(v) if !v.as_int().is_some_and(|n|(0..8).contains(&n))) {
                            return Err(fail("a pass pointer is an argument slot from 0 to 7"));
                        }
                    }
                    _ => {
                        return Err(fail(&format!(
                            "unknown shader pass field {key}; a pass takes blur (with edge, within and linear) or shader (with args and pointer), and scale"
                        )));
                    }
                }
            }
            if blur == shader {
                return Err(fail("a shader pass takes exactly one of blur: or shader:"));
            }
            if blur && args {
                return Err(fail("a blur pass takes no args"));
            }
            if edge && !blur {
                return Err(fail("edge:, within: and linear: apply to blur passes only"));
            }
            if pointer && blur {
                return Err(fail("pointer: applies to shader passes only"));
            }
            if shader && self.trust != Trust::App {
                return Err(fail(&format!(
                    "custom shader passes need app trust; a {} document may use blur passes only",
                    self.trust.name()
                )));
            }
        }
        Ok(())
    }

    pub(super) fn shader_prop(&mut self, args: &[Arg], fill: bool, scope: &Scope, loc: Location) -> Result<Prop> {
        let mut name = None;
        let mut positional = Vec::new();
        let mut fields = Vec::new();
        let mut instanced = false;
        let mut place = None;
        for arg in args {
            let at = arg.loc.unwrap_or(loc);
            let fail = |s: &str| error(s, Some(at));
            let ArgValue::Expr(e) = &arg.value else {
                return Err(fail("shader takes values, not actions"));
            };
            let Some(label) = arg.label.as_deref() else {
                if name.is_none() {
                    name = Some(e);
                } else {
                    positional.push(e.clone());
                }
                continue;
            };
            match label {
                "shader" | "name" => {
                    name = Some(e);
                    continue;
                }
                "textures" => {
                    if self.trust != Trust::App {
                        return Err(fail("independent shader textures require app trust"));
                    }
                    if matches!(e,Ast::List(v) if v.len()>2) {
                        return Err(fail("shader takes at most two independent textures"));
                    }
                }
                "animated" | "animatesArgs" => {}
                "fps" => {
                    if matches!(e,Ast::Literal(v) if !v.as_double().is_some_and(|n|n>0.0 && n<=240.0)) {
                        return Err(fail("fps: takes a frame rate from 1 to 240"));
                    }
                }
                "clock" => {
                    if let Ast::Record(options) = e
                        && let Some((key, _)) = options.iter().find(|(k, _)| !CLOCK.contains(&k.as_str()))
                    {
                        return Err(fail(&format!(
                            "unknown shader clock field {key}; a clock takes speed, boost, boostDuration, boostCurve, key, name, since, from, to, duration and curve"
                        )));
                    }
                }
                "passes" => self.check_shader_passes(e, at)?,
                "still" | "instances" | "place" if !fill => {
                    return Err(fail(&format!("{label}: belongs to MetalView")));
                }
                "still" => {}
                "instances" => {
                    let limit = if self.trust == Trust::App { 16384 } else { 512 };
                    if matches!(e,Ast::List(v) if v.len()>limit)
                        || matches!(e,Ast::Literal(v) if v.as_double().is_some_and(|n|n>limit as f64))
                    {
                        return Err(fail(&format!(
                            "MetalView takes at most {limit} instances in a {} document",
                            self.trust.name()
                        )));
                    }
                    instanced = true;
                }
                "place" => place = Some((e, at)),
                "args" => {
                    let Ast::List(items) = e else {
                        return Err(fail("shader args: takes a list"));
                    };
                    positional.extend_from_slice(items);
                    continue;
                }
                _ => return Err(fail(&format!("unknown shader argument {label}"))),
            }
            fields.push((label.to_owned(), e.clone()));
        }
        let name = name.ok_or_else(|| error("shader needs a function name", Some(loc)))?;
        if positional.len() > 8 {
            return Err(error("shader takes at most 8 arguments", Some(loc)));
        }
        if let Ast::Literal(Value::String(n)) = name {
            let builtin = BUILTINS.contains(&n.as_ref());
            if self.trust != Trust::App && !builtin {
                return Err(error(
                    format!(
                        "shader {n} is not one of the built-in shaders ({}) that a {} document may use",
                        BUILTINS.join(", "),
                        self.trust.name()
                    ),
                    Some(loc),
                ));
            }
            if matches!(&**n, "atlas" | "quad") != instanced && (builtin || !instanced) {
                let message = if instanced {
                    format!("MetalView(instances:) needs a LOOM_INSTANCE shader such as atlas or quad; {n} is not one")
                } else {
                    format!("{n} is an instanced shader; use it with MetalView(\"{n}\", instances: ...)")
                };
                return Err(error(message, Some(loc)));
            }
        }
        if let Some((e, at)) = place {
            if !instanced {
                return Err(error("place: needs instances: with how many instances to place", Some(at)));
            }
            let Ast::Literal(Value::String(n)) = e else {
                return Err(error("place: takes the name of a LOOM_PLACE shader", Some(at)));
            };
            return Err(error(format!("place: names {n}, which is not a shader block of this document"), Some(at)));
        }
        fields.insert(0, ("value".into(), name.clone()));
        fields.push(("args".into(), Ast::List(positional)));
        if fill {
            fields.push(("fill".into(), Ast::Literal(Value::Bool(true))));
        }
        Ok(Prop::new(PropKey::Shader, self.prop_value(&Ast::Record(fields), scope)?))
    }
}
