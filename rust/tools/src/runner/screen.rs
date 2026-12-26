use super::{
    Prepared,
    expression::{ALLOWED, Resolver},
    values::{export, reason, with_inputs},
};
use crate::{
    Value,
    protocol::{Fields, object},
    scenario::Scenario,
};
use loom_compiler::{Document, PropKey, Trust as Access, libraries::FunctionKind};
use loom_runtime::{
    binary::DecodeProfile,
    document::decode,
    environment::Environment,
    host::{Binding, Effect, Kind, Reply},
    model::{SlotId, Trust},
    session::{EvaluatedProperty, Event, Session},
};
use std::collections::BTreeMap;

fn error(doc: &Document, e: loom_runtime::values::Error) -> String {
    use loom_runtime::values::Error;
    match e {
        Error::UnboundFunction(i) | Error::MissingReply(i)
            if (i as usize) < doc.functions.len() =>
        {
            format!("{}: {e:?}", doc.functions[i as usize])
        }
        _ => reason(e),
    }
}
fn trust(t: Access) -> Trust {
    match t {
        Access::App => Trust::App,
        Access::User => Trust::User,
        Access::Untrusted => Trust::Untrusted,
    }
}
fn slot(doc: &Document, name: &str) -> Result<SlotId, String> {
    doc.state
        .iter()
        .position(|s| &*s.name == name)
        .map(|i| SlotId(i as u32))
        .ok_or_else(|| format!("unknown state slot {name}"))
}
fn answer(v: &Value) -> &Value {
    if ["value", "reply", "replies", "publish"]
        .iter()
        .any(|k| v.contains(k))
    {
        v.field("value")
    } else {
        v
    }
}

enum Target {
    Source(SlotId, u64),
    Reply(u64, u8, bool),
}
struct Pending {
    time: f64,
    target: Target,
    value: Value,
}

pub(super) struct Screen<'a> {
    pub doc: &'a Document,
    pub runtime: Session<'a>,
    pub events: Vec<(String, Vec<Value>)>,
    pub calls: Vec<(String, Vec<Value>)>,
    scenario: &'a Scenario,
    cursors: BTreeMap<String, usize>,
    pending: Vec<Pending>,
    time: f64,
}

impl Screen<'_> {
    pub fn run<T>(
        p: &Prepared,
        scenario: &Scenario,
        play: impl FnOnce(&mut Screen<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let doc = &p.compiled;
        let mut values = scenario.state.values().collect::<Vec<_>>();
        let slots = scenario
            .state
            .keys()
            .map(|k| slot(doc, k))
            .collect::<Result<Vec<_>, _>>()?;
        let mut functions = Vec::new();
        for name in &doc.functions {
            let Some(f) = p.registry.function(name) else {
                continue;
            };
            if f.kind == FunctionKind::Pure
                && !scenario.libraries.contains_key(&**name)
                && (name.starts_with("format.") || name.starts_with("text."))
            {
                continue;
            }
            let result = if f.kind == FunctionKind::Pure {
                Some(scenario.libraries.get(&**name).unwrap_or(&Value::Null)).map(|v| {
                    values.push(answer(v));
                    values.len() - 1
                })
            } else {
                None
            };
            functions.push((f, result));
        }
        with_inputs(&values, |inputs| {
            let initial = slots
                .into_iter()
                .zip(inputs.iter().copied())
                .collect::<Vec<_>>();
            let replies = functions
                .iter()
                .map(|(_, i)| {
                    i.map(|i| Reply {
                        arguments: &[],
                        value: inputs[i],
                    })
                })
                .collect::<Vec<_>>();
            let bindings = functions
                .iter()
                .zip(&replies)
                .map(|((f, _), r)| Binding {
                    name: &f.name,
                    kind: match f.kind {
                        FunctionKind::Action => Kind::Action,
                        FunctionKind::Pure => Kind::Pure,
                        FunctionKind::Source => Kind::Source,
                        FunctionKind::Async => Kind::Async,
                    },
                    access: trust(f.access),
                    min_arguments: *f.arity().start() as u8,
                    max_arguments: *f.arity().end() as u8,
                    replies: r.as_slice(),
                })
                .collect::<Vec<_>>();
            let mut strings = scenario
                .strings
                .iter()
                .filter_map(|(k, v)| Some((k.as_str(), v.as_str()?)))
                .collect::<Vec<_>>();
            strings.extend(
                p.strings
                    .iter()
                    .filter(|(k, _)| !scenario.strings.contains_key(*k))
                    .copied(),
            );
            let environment = Environment::new(&strings, &[]).map_err(reason)?;
            let decoded = decode(&p.bytes, DecodeProfile::Bundled).map_err(reason)?;
            let runtime = Session::open_with_environment(
                decoded,
                trust(p.trust),
                &initial,
                &bindings,
                environment,
            )
            .map_err(|e| error(doc, e))?;
            let mut screen = Screen {
                doc,
                runtime,
                events: vec![],
                calls: vec![],
                scenario,
                cursors: BTreeMap::new(),
                pending: vec![],
                time: 0.,
            };
            screen.record()?;
            screen.advance(0.)?;
            play(&mut screen)
        })
    }

    fn record(&mut self) -> Result<(), String> {
        let values = self.runtime.values();
        for effect in self.runtime.effects() {
            let (function, args, target) = match effect {
                Effect::Emit { name, args } => {
                    let name = values.string(*name).map_err(reason)?;
                    let args = args
                        .iter()
                        .map(|v| export(values, *v))
                        .collect::<Result<_, _>>()?;
                    self.events.push((name.to_owned(), args));
                    continue;
                }
                Effect::Action { function, args } => (*function, args, None),
                Effect::Await {
                    function,
                    branch,
                    request,
                    args,
                    ..
                } => (
                    *function,
                    args,
                    Some(Target::Reply(*request, *branch, false)),
                ),
                Effect::Subscribe {
                    slot,
                    function,
                    generation,
                    args,
                } => (*function, args, Some(Target::Source(*slot, *generation))),
                Effect::CancelAwait { request, branch } => {
                    self.pending.retain(
                        |p| !matches!(p.target,Target::Reply(r,b,_) if r==*request&&b==*branch),
                    );
                    continue;
                }
            };
            let name = self.doc.functions[function as usize].as_ref();
            let args = args
                .iter()
                .map(|v| export(values, *v))
                .collect::<Result<Vec<_>, _>>()?;
            let mut script = self.scenario.libraries.get(name);
            if let Some(sequence) = script.and_then(|v| v.field("sequence").as_list()) {
                let index = self.cursors.entry(name.to_owned()).or_default();
                script = sequence.get(*index);
                if script.is_none() {
                    return Err(format!(
                        "{name}: mock responses exhausted at call {}",
                        *index + 1
                    ));
                }
                *index += 1;
            } else if let Some(table) = script.and_then(|v| v.field("byArgument").as_record()) {
                script = table.get(&args.first().map(Value::text).unwrap_or_default());
            }
            self.calls.push((name.to_owned(), args));
            if let Some(mut target) = target
                && let Some(script) = script
            {
                let delay = script.field("delayMs").as_double().unwrap_or(0.);
                if !(0.0..=3_600_000.).contains(&delay) {
                    return Err(format!("{name}: delayMs is out of range"));
                }
                let mut value = answer(script);
                if let Target::Reply(_, _, ref mut failed) = target
                    && script.contains("error")
                {
                    *failed = true;
                    value = script.field("error");
                }
                self.pending.push(Pending {
                    time: self.time + delay,
                    target,
                    value: value.clone(),
                })
            }
        }
        Ok(())
    }
    pub(super) fn advance(&mut self, millis: f64) -> Result<(), String> {
        if !(0.0..=3_600_000.).contains(&millis) {
            return Err("advance requires milliseconds between 0 and 3600000".into());
        }
        let end = self.time + millis;
        for _ in 0..10_000 {
            let due = self
                .pending
                .iter()
                .enumerate()
                .filter(|(_, p)| p.time <= end)
                .min_by(|a, b| a.1.time.total_cmp(&b.1.time))
                .map(|(i, p)| (i, p.time));
            let next = due.map_or(end, |(_, t)| t);
            if next > self.time {
                self.time = next;
                self.runtime
                    .step(&[Event::Clock(next / 1000.)])
                    .map_err(reason)?;
                self.record()?;
                continue;
            }
            let Some((i, _)) = due else { return Ok(()) };
            let pending = self.pending.remove(i);
            with_inputs(&[&pending.value], |values| {
                let value = values[0];
                let event = match pending.target {
                    Target::Reply(request, branch, fail) => Event::Reply {
                        request,
                        branch,
                        answer: if fail { Err(value) } else { Ok(value) },
                    },
                    Target::Source(slot, generation) => Event::Source {
                        slot,
                        generation,
                        value,
                    },
                };
                self.runtime.step(&[event]).map_err(|e| error(self.doc, e))
            })?;
            self.record()?;
        }
        Err("too many mock responses".into())
    }
    pub fn step(&mut self, events: &[Event<'_>]) -> Result<(), String> {
        self.runtime.step(events).map_err(|e| error(self.doc, e))?;
        self.record()?;
        self.advance(0.)
    }
    pub fn set(&mut self, fields: &BTreeMap<String, Value>) -> Result<(), String> {
        if fields.is_empty() {
            return Err("set needs at least one state slot".into());
        }
        let slots = fields
            .keys()
            .map(|k| slot(self.doc, k))
            .collect::<Result<Vec<_>, _>>()?;
        with_inputs(&fields.values().collect::<Vec<_>>(), |values| {
            let updates = slots
                .into_iter()
                .zip(values)
                .map(|(s, v)| Event::Set(s, *v))
                .collect::<Vec<_>>();
            self.step(&updates)
        })
    }

    pub fn prop(&self, index: usize, key: PropKey) -> Option<&EvaluatedProperty> {
        self.runtime
            .instances()
            .get(index)?
            .properties
            .slice(self.runtime.properties())?
            .iter()
            .rev()
            .find(|p| p.key == key as u16)
    }
    pub fn property(&self, index: usize, key: PropKey) -> Option<Value> {
        export(self.runtime.values(), self.prop(index, key)?.value).ok()
    }
    pub fn index(&self, id: &str) -> Option<usize> {
        self.runtime.instances().iter().enumerate().find_map(|(i,_)|{
            let p=self.prop(i,PropKey::Id)?;
            matches!(p.value,loom_runtime::model::Value::String(k) if self.runtime.values().string(k).ok()==Some(id)).then_some(i)
        })
    }
    pub fn parent(&self, index: usize) -> Option<usize> {
        self.runtime.instances()[index].parent.map(|i| i as usize)
    }
    pub fn flag(&self, index: usize, key: PropKey) -> bool {
        self.prop(index, key)
            .is_some_and(|p| self.runtime.values().truth(p.value).unwrap_or(false))
    }
    pub fn ancestors(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(index), |i| self.parent(*i))
    }
    pub fn element(&self, id: &str) -> Value {
        let Some(i) = self.index(id) else {
            return object([
                ("exists", Value::Bool(false)),
                ("visible", Value::Bool(false)),
            ]);
        };
        let visible = !self.ancestors(i).any(|n| self.flag(n, PropKey::Hidden));
        let text = |index| {
            self.property(index, PropKey::Text)
                .map(|s| s.text())
                .filter(|s| !s.is_empty() && !self.flag(index, PropKey::Hidden))
        };
        let text = text(i).unwrap_or_else(|| {
            (i + 1..self.runtime.instances().len())
                .filter(|n| self.ancestors(*n).any(|p| p == i))
                .filter_map(text)
                .collect::<Vec<_>>()
                .join(" ")
        });
        object([
            ("exists", Value::Bool(true)),
            ("visible", Value::Bool(visible)),
            ("disabled", Value::Bool(self.flag(i, PropKey::Disabled))),
            ("text", Value::string(&text)),
            ("scrollOffset", Value::Double(0.)),
        ])
    }
}

impl Resolver for Screen<'_> {
    fn resolve(&self, name: &str, args: &[Value]) -> Result<Value, String> {
        match name {
            "element" | "state" => {
                if args.len() != 1 {
                    return Err(format!("{name} expects 1 positional arguments"));
                }
                let id = args[0]
                    .as_str()
                    .ok_or_else(|| format!("{name} argument 1 must be a string"))?;
                if name == "element" {
                    return Ok(self.element(id));
                }
                export(
                    self.runtime.values(),
                    self.runtime.state()[slot(self.doc, id)?.0 as usize],
                )
            }
            "call" => {
                let Some(function) = args
                    .first()
                    .and_then(Value::as_str)
                    .filter(|_| args.len() <= 2)
                else {
                    return Err("call takes a function name and a list of arguments: call(\"statusText\", [[\"count\": 3]])".into());
                };
                let values = if args.len() == 1 {
                    &[][..]
                } else {
                    args[1].as_list().ok_or_else(||format!("the arguments of call(\"{function}\", …) must be a list: call(\"{function}\", [first, second])"))?
                };
                if function == "call" {
                    return Err("unknown function call".into());
                }
                self.resolve(function, values)
            }
            "imageSize" if args.len() != 1 => Err("imageSize takes one image name".into()),
            _ if self.doc.handlers.iter().any(|h| &*h.name == name) => Err(format!(
                "{name} is an on handler, and a test expression calls only pure functions; run it with handle(\"{name}\", args: […]) and expect the state it sets"
            )),
            _ if name.contains('.') => Err(format!(
                "{name} is a library function, and a test expression calls only the document's pure functions; mock it under \"libraries\" in the mock file and call the document function that uses it"
            )),
            _ => Err(format!(
                "unknown function {name} in a test: the document has no func {name}. {ALLOWED}"
            )),
        }
    }
}
