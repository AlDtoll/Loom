use crate::document::Document;
use crate::model::{SlotId, StringId, Trust, Value};
use crate::session::Input;
use crate::values::{Arena, Error, Result, Values};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pure,
    Action,
    Source,
    Async,
}

#[derive(Clone, Copy, Debug)]
pub struct Reply<'a> {
    pub arguments: &'a [Input<'a>],
    pub value: Input<'a>,
}

#[derive(Clone, Copy, Debug)]
pub struct Binding<'a> {
    pub name: &'a str,
    pub kind: Kind,
    pub access: Trust,
    pub min_arguments: u8,
    pub max_arguments: u8,
    pub replies: &'a [Reply<'a>],
}

pub trait PureHost: Sync {
    fn reply(&self, name: &str, values: Values<'_>, args: &[Value]) -> Result<Option<Input<'_>>>;
}

#[derive(Clone, Copy)]
struct Resolved<'a> {
    binding: Binding<'a>,
    standard: bool,
}

fn standard(name: &str) -> Option<Resolved<'_>> {
    let (min_arguments, max_arguments) = match name {
        "format.bytes"
        | "format.duration"
        | "format.number"
        | "format.dateTime"
        | "format.time"
        | "format.double"
        | "text.withoutEmoji"
        | "text.trimCharacters"
        | "text.double"
        | "text.digits"
        | "text.number" => (1, 1),
        "format.percent" | "format.languageName" | "format.regionName" | "format.scriptName" => {
            (1, 2)
        }
        "format.currency" => (2, 3),
        "text.find" => (2, 2),
        "text.replacing" | "time.dayStart" => (3, 3),
        "time.dateParts" => (1, 2),
        "time.tzOffset" => (0, 1),
        _ => return None,
    };
    Some(Resolved {
        binding: Binding {
            name,
            kind: Kind::Pure,
            access: Trust::Untrusted,
            min_arguments,
            max_arguments,
            replies: &[],
        },
        standard: true,
    })
}

pub(crate) struct Hosts<'a> {
    functions: Vec<Option<Resolved<'a>>>,
    pub(crate) environment: Option<Box<crate::environment::Environment<'a>>>,
}

impl<'a> Hosts<'a> {
    pub(crate) fn resolve(document: &Document<'a>, bindings: &[Binding<'a>]) -> Result<Self> {
        let mut names = std::collections::HashMap::new();
        for &binding in bindings {
            if binding.min_arguments > binding.max_arguments
                || binding.max_arguments > 16
                || names.insert(binding.name, binding).is_some()
            {
                return Err(Error::InvalidReference);
            }
        }
        Ok(Self {
            functions: document
                .functions
                .iter()
                .map(|&id| {
                    document.constants.string(id).and_then(|name| {
                        names
                            .get(name)
                            .copied()
                            .map(|binding| Resolved {
                                binding,
                                standard: false,
                            })
                            .or_else(|| standard(name))
                    })
                })
                .collect(),
            environment: None,
        })
    }

    pub(crate) fn get(
        &self,
        function: u32,
        kind: Kind,
        arity: usize,
        trust: Trust,
    ) -> Result<Binding<'a>> {
        let b = self
            .functions
            .get(function as usize)
            .copied()
            .flatten()
            .ok_or(Error::UnboundFunction(function))?
            .binding;
        if b.access > trust || b.kind != kind {
            return Err(Error::AccessDenied);
        }
        if !(b.min_arguments as usize..=b.max_arguments as usize).contains(&arity) {
            return Err(Error::InvalidReference);
        }
        Ok(b)
    }

    pub(crate) fn pure(
        &self,
        doc: &Document<'_>,
        arena: &mut Arena,
        function: u32,
        args: &[Value],
        trust: Trust,
    ) -> Result<Value> {
        let b = self.get(function, Kind::Pure, args.len(), trust)?;
        if self.functions[function as usize].is_some_and(|f| f.standard) {
            let result = crate::builtins::standard::call(&doc.constants, arena, b.name, args);
            if matches!(result, Err(Error::Unsupported(_)))
                && let Some(env) = self.environment.as_deref()
                && let Some(value) = env.library(&doc.constants, arena, b.name, args)?
            {
                return Ok(value);
            }
            return result;
        }
        for reply in b.replies {
            if arguments_match(&doc.constants, arena, reply.arguments, args)? {
                return reply.value.value(&doc.constants, arena);
            }
        }
        if let Some(host) = self.environment.as_deref().and_then(|env| env.pure)
            && let Some(input) = host.reply(
                b.name,
                Values {
                    constants: &doc.constants,
                    arena,
                },
                args,
            )?
        {
            return input.value(&doc.constants, arena);
        }
        Err(Error::MissingReply(function))
    }
}

#[derive(Debug)]
pub enum Effect {
    Await {
        request: u64,
        branch: u8,
        function: u32,
        args: Vec<Value>,
        deadline: f64,
    },
    CancelAwait {
        request: u64,
        branch: u8,
    },
    Action {
        function: u32,
        args: Vec<Value>,
    },
    Emit {
        name: StringId,
        args: Vec<Value>,
    },
    Subscribe {
        slot: SlotId,
        function: u32,
        args: Vec<Value>,
        generation: u64,
    },
}

#[derive(Debug)]
pub(crate) struct Subscription {
    pub args: Vec<Value>,
    pub generation: u64,
}

pub(crate) fn arguments_match(
    constants: &crate::binary::Constants<'_>,
    arena: &mut Arena,
    expected_args: &[Input<'_>],
    args: &[Value],
) -> Result<bool> {
    if expected_args.len() != args.len() {
        return Ok(false);
    }
    let mark = arena.mark();
    let matched = (|| {
        for (&expected, &actual) in expected_args.iter().zip(args) {
            let expected = expected.value(constants, arena)?;
            if !(Values {
                constants: constants,
                arena,
            })
            .equal(expected, actual)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    })();
    arena.rewind(mark);
    matched
}

impl Effect {
    pub(crate) fn transfer(&self, values: Values<'_>, arena: &mut Arena) -> Result<Self> {
        let mut copy = |args: &[Value]| {
            args.iter()
                .map(|&v| values.transfer(v, arena, 0))
                .collect::<Result<Vec<_>>>()
        };
        Ok(match *self {
            Self::Await {
                request,
                branch,
                function,
                ref args,
                deadline,
            } => Self::Await {
                request,
                branch,
                function,
                args: copy(args)?,
                deadline,
            },
            Self::CancelAwait { request, branch } => Self::CancelAwait { request, branch },
            Self::Action { function, ref args } => Self::Action {
                function,
                args: copy(args)?,
            },
            Self::Emit { name, ref args } => Self::Emit {
                name,
                args: copy(args)?,
            },
            Self::Subscribe {
                slot,
                function,
                ref args,
                generation,
            } => Self::Subscribe {
                slot,
                function,
                args: copy(args)?,
                generation,
            },
        })
    }
}
