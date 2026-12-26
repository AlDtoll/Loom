use super::*;
use crate::document::Instruction;

pub(super) enum Write<'a> {
    Direct(Input<'a>),
    Handler {
        expression: ExprId,
        arguments: &'a [Input<'a>],
        parameters: u8,
    },
}

impl Session<'_> {
    pub(super) fn simple_handler<'a>(
        &self,
        name: &str,
        arguments: &'a [Input<'a>],
    ) -> Option<(SlotId, Write<'a>)> {
        if !self.frame.watches.is_empty() || !self.frame.subscriptions.is_empty() {
            return None;
        }
        let doc = &self.document;
        let handler = doc
            .handlers
            .iter()
            .find(|h| doc.constants.string(h.name) == Some(name))?;
        let program = &doc.program;
        let action = program.actions.get(handler.action.0 as usize)?;
        if action.exclusive {
            return None;
        }
        let [ActionOp::Set(slot, expression)] = action.ops.slice(&program.operations)? else {
            return None;
        };
        let code = program
            .expressions
            .get(expression.0 as usize)?
            .slice(&program.instructions)?;
        if code.len() > 64
            || code.iter().any(|op| {
                matches!(
                    op,
                    Instruction::Host(..)
                        | Instruction::Call(..)
                        | Instruction::Apply(..)
                        | Instruction::Each(..)
                        | Instruction::Field(..)
                        | Instruction::Index
                )
            })
        {
            return None;
        }
        Some((
            *slot,
            Write::Handler {
                expression: *expression,
                arguments,
                parameters: handler.parameters,
            },
        ))
    }
}

impl Write<'_> {
    pub(super) fn value(&self, turn: &mut Turn<'_, '_>) -> Result<Value> {
        match *self {
            Self::Direct(input) => input.value(&turn.doc.constants, &mut turn.state.arena),
            Self::Handler {
                expression,
                arguments,
                parameters,
            } => {
                let mut locals = Vec::with_capacity(parameters as usize);
                for argument in arguments.iter().take(parameters as usize) {
                    locals.push(argument.value(&turn.doc.constants, &mut turn.state.arena)?);
                }
                locals.resize(parameters as usize, Value::Null);
                turn.budget.charge(1)?;
                turn.state.reads.clear();
                turn.eval(expression, &locals)
            }
        }
    }
}
