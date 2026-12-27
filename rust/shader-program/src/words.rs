use crate::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum Op {
    Const, Copy, Put, Load, Store, Offset, Select, Branch, Loop, Call, Exit, Skip, Done, End, Sample,
    Negate, NegateInt, Not, BitNot, FloatToInt, FloatToUint, IntToFloat, UintToFloat, BoolToInt,
    Add, Subtract, Multiply, Divide, AddInt, SubtractInt, MultiplyInt, DivideInt, DivideUint, RemainderInt,
    RemainderUint,
    Less, LessEqual, Equal, NotEqual, LessInt, LessEqualInt, LessUint, LessEqualUint, BitEqual, BitNotEqual, And, Or,
    BitAnd, BitOr, BitXor, ShiftLeft, ShiftRightInt, ShiftRightUint,
    Min, Max, MinInt, MaxInt, MinUint, MaxUint, AbsInt, Abs, Sign, Floor, Ceil, Round, Trunc, Sqrt,
    Exp, Exp2, Log, Log2, Sin, Cos, Tan, Asin, Acos, Atan, Sinh, Cosh, Tanh, Pow, Atan2,
    Clamp, Mix, Fma, Dot, Dfdx, Dfdy, Smoothstep,
}

const VERSION: u32 = 1;
const MAX_REGISTERS: usize = 1 << 14;
const MAX_WORDS: usize = 1 << 18;
const STEADY_FROM: usize = 6;
const ARGUMENTS: usize = 12;
const INPUTS: usize = 44;

#[derive(Clone, Copy, Debug)]
struct Part {
    at: usize,
    ty: Type,
}

impl Part {
    fn width(self) -> usize {
        self.ty.components()
    }
    fn operand(self) -> (usize, usize) {
        (self.at, self.width())
    }
    fn lane(self, i: usize) -> Self {
        Self { at: self.at + i, ty: Type::FLOAT }
    }
}

struct Writer<'a> {
    program: &'a Program,
    steady: Vec<bool>,
    setup: Vec<u32>,
    body: Vec<u32>,
    constants: HashMap<u32, usize>,
    globals: Vec<Part>,
    functions: Vec<(Vec<Part>, Part)>,
    locals: Vec<Part>,
    result: Part,
}

impl Program {
    pub fn words(&self) -> Result<Vec<u32>> {
        self.validate()?;
        let mut writer = Writer {
            program: self,
            steady: (0..INPUTS).map(|i| i >= STEADY_FROM).collect(),
            setup: Vec::new(),
            body: Vec::new(),
            constants: HashMap::new(),
            globals: Vec::new(),
            functions: Vec::new(),
            locals: Vec::new(),
            result: Part { at: 0, ty: Type::FLOAT4 },
        };
        writer.whole()
    }
}

fn is_run(lanes: &[u8]) -> bool {
    lanes.windows(2).all(|pair| pair[0] + 1 == pair[1])
}

fn literal(index: &Expr, count: usize) -> Option<usize> {
    match *index {
        Expr::Int(value) => Some((value.max(0) as usize).min(count - 1)),
        Expr::Uint(value) => Some((value as usize).min(count - 1)),
        _ => None,
    }
}

fn word(op: Op, count: usize, target: usize, [a, b, c]: [usize; 3], strides: u32) -> [u32; 5] {
    [op as u32 | strides << 8 | (count as u32) << 16, target as u32, a as u32, b as u32, c as u32]
}

impl Writer<'_> {
    fn whole(&mut self) -> Result<Vec<u32>> {
        let program = self.program;
        for (&ty, values) in program.globals.iter().zip(&program.global_values) {
            let whole = self.part(ty)?;
            let width = ty.element().components();
            for (i, value) in values.iter().enumerate() {
                let made = self.expression(value)?;
                self.copy(made, whole.at + i * width);
            }
            self.globals.push(whole);
        }
        let mut bodies = Vec::new();
        for function in &program.functions {
            self.locals = function.locals.iter().map(|&ty| self.part(ty)).collect::<Result<_>>()?;
            self.result = self.part(function.returns)?;
            let zero = self.constant(0)?;
            let cleared: Vec<_> = self.locals.iter().skip(function.parameters).copied().chain([self.result]).collect();
            for local in cleared {
                self.write(Op::Copy, local.width(), local.at, [zero, 0, 0], 0);
            }
            self.block(&function.body)?;
            self.functions.push((std::mem::take(&mut self.locals), self.result));
            bodies.append(&mut self.body);
            bodies.push(Op::End as u32);
            if bodies.len() + self.setup.len() > MAX_WORDS {
                return Err("the program is too long".into());
            }
        }
        let head = [VERSION, self.steady.len() as u32, self.result.at as u32, self.result.width() as u32, self.functions.len() as u32];
        Ok(head.into_iter().chain(self.setup.drain(..)).chain([Op::End as u32]).chain(bodies).collect())
    }

    fn part(&mut self, ty: Type) -> Result<Part> {
        let made = Part { at: self.steady.len(), ty };
        if made.at + made.width() > MAX_REGISTERS {
            return Err("the program needs too many values".into());
        }
        self.steady.resize(made.at + made.width(), false);
        Ok(made)
    }

    fn constant(&mut self, bits: u32) -> Result<usize> {
        if let Some(&known) = self.constants.get(&bits) {
            return Ok(known);
        }
        let made = self.part(Type::FLOAT)?.at;
        self.setup.extend([Op::Const as u32 | 1 << 16, made as u32, bits, 0, 0]);
        self.steady[made] = true;
        self.constants.insert(bits, made);
        Ok(made)
    }

    fn value(&mut self, number: f32) -> Result<Part> {
        Ok(Part { at: self.constant(number.to_bits())?, ty: Type::FLOAT })
    }

    fn write(&mut self, op: Op, count: usize, target: usize, operands: [usize; 3], strides: u32) {
        self.body.extend(word(op, count, target, operands, strides));
    }

    fn is_steady(&self, (at, width): (usize, usize)) -> bool {
        self.steady[at..at + width].iter().all(|&steady| steady)
    }

    fn make_over(&mut self, op: Op, ty: Type, operands: &[(usize, usize)], count: usize) -> Result<Part> {
        let made = self.part(ty)?;
        let (mut strides, mut at) = (0, [0; 3]);
        for (i, &(place, width)) in operands.iter().enumerate() {
            at[i] = place;
            strides |= u32::from(width > 1) << i;
        }
        let step = word(op, count, made.at, at, strides);
        if operands.iter().all(|&operand| self.is_steady(operand)) {
            self.setup.extend(step);
            self.steady[made.at..made.at + made.width()].fill(true);
        } else {
            self.body.extend(step);
        }
        Ok(made)
    }

    fn make_as(&mut self, op: Op, ty: Type, operands: &[(usize, usize)]) -> Result<Part> {
        self.make_over(op, ty, operands, ty.components())
    }

    fn make(&mut self, op: Op, operands: &[Part]) -> Result<Part> {
        let widest = operands.iter().copied().reduce(|a, b| if a.width() < b.width() { b } else { a });
        let places: Vec<_> = operands.iter().map(|part| part.operand()).collect();
        self.make_as(op, widest.map_or(Type::FLOAT, |part| part.ty), &places)
    }

    fn copy(&mut self, source: Part, target: usize) {
        let strides = u32::from(source.width() > 1);
        let step = word(Op::Copy, source.width(), target, [source.at, 0, 0], strides);
        if self.is_steady(source.operand()) && self.body.is_empty() && self.functions.is_empty() && self.locals.is_empty() {
            self.setup.extend(step);
            self.steady[target..target + source.width()].fill(true);
        } else {
            self.body.extend(step);
        }
    }

    fn block(&mut self, statements: &[Stmt]) -> Result<()> {
        for statement in statements {
            self.statement(statement)?;
        }
        if self.body.len() > MAX_WORDS { Err("the program is too long".into()) } else { Ok(()) }
    }

    fn statement(&mut self, statement: &Stmt) -> Result<()> {
        match statement {
            Stmt::Assign(slot, path, value) => return self.assign(self.locals[*slot], path, value),
            Stmt::Branch(condition, yes, no) => {
                let test = self.expression(condition)?;
                self.body.extend([Op::Branch as u32, test.at as u32]);
                self.block(yes)?;
                self.body.push(Op::End as u32);
                self.block(no)?;
                self.body.push(Op::End as u32);
            }
            Stmt::Loop { slot, start, count, step, body } => {
                let at = self.locals[*slot].at as u32;
                self.body.extend([Op::Loop as u32, at, *start as u32, *count as u32, *step as u32]);
                self.block(body)?;
                self.body.push(Op::End as u32);
            }
            Stmt::Result(value) => {
                if let Some(value) = value {
                    let made = self.expression(value)?;
                    self.write(Op::Put, made.width(), self.result.at, [made.at, 0, 0], 7);
                }
                self.body.push(Op::Done as u32);
            }
            Stmt::Exit => self.body.push(Op::Exit as u32),
            Stmt::Skip => self.body.push(Op::Skip as u32),
        }
        Ok(())
    }

    fn assign(&mut self, local: Part, path: &[PathStep], value: &Expr) -> Result<()> {
        let (mut ty, mut fixed, mut moving, mut reach, mut lanes) = (local.ty, local.at, None, 0, None);
        for step in path {
            match step {
                PathStep::Swizzle(parts) => lanes = Some(parts),
                PathStep::Index(index) => {
                    let count = ty.len_for_index();
                    ty = ty.element();
                    if let Some(known) = literal(index, count) {
                        fixed += known * ty.components();
                    } else {
                        let place = self.offset(index, count, ty.components())?;
                        moving = Some(match moving {
                            Some(before) => self.make(Op::AddInt, &[before, place])?,
                            None => place,
                        });
                        reach += (count - 1) * ty.components();
                    }
                }
            }
        }
        let mut made = self.expression(value)?;
        if made.at < local.at + local.width() && local.at < made.at + made.width() {
            let held = self.part(made.ty)?;
            self.write(Op::Copy, made.width(), held.at, [made.at, 0, 0], 7);
            made = held;
        }
        let runs: Vec<(usize, usize, usize)> = match lanes {
            Some(lanes) if !is_run(lanes) => {
                lanes.iter().enumerate().map(|(i, &lane)| (fixed + usize::from(lane), made.at + i, 1)).collect()
            }
            _ => vec![(fixed + lanes.map_or(0, |lanes| usize::from(lanes[0])), made.at, made.width())],
        };
        for (at, from, count) in runs {
            match moving {
                Some(moving) => self.write(Op::Store, count, at, [from, moving.at, reach], 7),
                None => self.write(Op::Put, count, at, [from, 0, 0], 7),
            }
        }
        Ok(())
    }

    fn offset(&mut self, index: &Expr, count: usize, width: usize) -> Result<Part> {
        let from = self.expression(index)?;
        let made = self.part(Type::INT)?;
        self.write(Op::Offset, 1, made.at, [from.at, count, width], u32::from(from.ty.scalar == Scalar::Uint));
        Ok(made)
    }

    fn element(&mut self, whole: Part, index: &Expr) -> Result<Part> {
        let (count, ty) = (whole.ty.len_for_index(), whole.ty.element());
        if let Some(known) = literal(index, count) {
            return Ok(Part { at: whole.at + known * ty.components(), ty });
        }
        let place = self.offset(index, count, ty.components())?;
        let made = self.part(ty)?;
        self.write(Op::Load, made.width(), made.at, [whole.at, place.at, (count - 1) * ty.components()], 7);
        Ok(made)
    }

    fn expression(&mut self, expression: &Expr) -> Result<Part> {
        Ok(match expression {
            Expr::Float(value) => self.value(*value)?,
            Expr::Int(value) => Part { at: self.constant(*value as u32)?, ty: Type::INT },
            Expr::Uint(value) => Part { at: self.constant(*value)?, ty: Type::UINT },
            Expr::Bool(value) => Part { ty: Type::BOOL, ..self.value(f32::from(u8::from(*value)))? },
            Expr::Local(slot) => self.locals[*slot],
            Expr::Global(index) => self.globals[*index],
            Expr::Input(input) => {
                let at = match input {
                    Input::Position => 0,
                    Input::Color => 2,
                    Input::Size => STEADY_FROM,
                    Input::Time => 8,
                    Input::Scale => 9,
                    Input::TargetSize => 10,
                    _ => return Err(format!("{} has no value here", input.name())),
                };
                Part { at, ty: input.ty() }
            }
            Expr::Argument(index) => self.element(Part { at: ARGUMENTS, ty: Type { count: 8, ..Type::FLOAT4 } }, index)?,
            Expr::Unary(op, operand) => {
                let from = self.expression(operand)?;
                let op = match op {
                    Unary::Negate if from.ty.scalar == Scalar::Float => Op::Negate,
                    Unary::Negate => Op::NegateInt,
                    Unary::Not => Op::Not,
                    Unary::BitNot => Op::BitNot,
                };
                self.make(op, &[from])?
            }
            Expr::Binary(op, a, b) => {
                let (a, b) = (self.expression(a)?, self.expression(b)?);
                self.binary(*op, a, b)?
            }
            Expr::Select(condition, yes, no) => {
                let (test, a, b) = (self.expression(condition)?, self.expression(yes)?, self.expression(no)?);
                self.make_as(Op::Select, a.ty, &[a.operand(), b.operand(), (test.at, 1)])?
            }
            Expr::Call(index, arguments) => self.call(*index, arguments)?,
            Expr::Intrinsic(kind, arguments) => {
                let parts = self.expressions(arguments)?;
                self.intrinsic(*kind, &parts)?
            }
            Expr::Construct(ty, arguments) => {
                let parts = self.expressions(arguments)?;
                self.construct(*ty, &parts)?
            }
            Expr::Convert(scalar, operand) => {
                let from = self.expression(operand)?;
                let ty = Type { scalar: *scalar, ..from.ty };
                let op = match (from.ty.scalar, scalar) {
                    (Scalar::Float, Scalar::Int) => Op::FloatToInt,
                    (Scalar::Float, Scalar::Uint) => Op::FloatToUint,
                    (Scalar::Int, Scalar::Float) => Op::IntToFloat,
                    (Scalar::Uint, Scalar::Float) => Op::UintToFloat,
                    (Scalar::Bool, Scalar::Int | Scalar::Uint) => Op::BoolToInt,
                    _ => return Ok(Part { at: from.at, ty }),
                };
                self.make_as(op, ty, &[from.operand()])?
            }
            Expr::Swizzle(operand, lanes) => {
                let from = self.expression(operand)?;
                let ty = Type::vector(from.ty.scalar, lanes.len() as u8);
                if is_run(lanes) {
                    return Ok(Part { at: from.at + usize::from(lanes[0]), ty });
                }
                let element = from.ty.element();
                let parts: Vec<_> = lanes.iter().map(|&lane| Part { at: from.at + usize::from(lane), ty: element }).collect();
                self.join(ty, &parts)?
            }
            Expr::Index(whole, index) => {
                let whole = self.expression(whole)?;
                self.element(whole, index)?
            }
            Expr::Sample(image, place, level) => {
                let from = self.expression(place)?;
                let level = match level {
                    Some(level) => self.expression(level)?.at + 1,
                    None => 0,
                };
                let made = self.part(Type::FLOAT4)?;
                let picture = match image {
                    Image::Layer => 0,
                    Image::Source => 1,
                    Image::Input0 => 2,
                    Image::Input1 => 3,
                };
                self.write(Op::Sample, 4, made.at, [from.at, picture, level], 7);
                made
            }
        })
    }

    fn expressions(&mut self, parts: &[Expr]) -> Result<Vec<Part>> {
        parts.iter().map(|part| self.expression(part)).collect()
    }

    fn join(&mut self, ty: Type, parts: &[Part]) -> Result<Part> {
        let made = self.part(ty)?;
        let steady = parts.iter().all(|part| self.is_steady(part.operand()));
        let mut at = made.at;
        for from in parts {
            let step = word(Op::Copy, from.width(), at, [from.at, 0, 0], u32::from(from.width() > 1));
            if steady { self.setup.extend(step) } else { self.body.extend(step) }
            at += from.width();
        }
        if steady {
            self.steady[made.at..made.at + made.width()].fill(true);
        }
        Ok(made)
    }

    fn construct(&mut self, ty: Type, parts: &[Part]) -> Result<Part> {
        let &[only] = parts else { return self.join(ty, parts) };
        if only.width() == ty.components() {
            return Ok(Part { at: only.at, ty });
        }
        if ty.is_matrix() {
            let zero = self.value(0.)?;
            let next = usize::from(ty.size) + 1;
            let parts: Vec<_> = (0..ty.components()).map(|i| if i % next == 0 { only } else { zero }).collect();
            return self.join(ty, &parts);
        }
        self.make_as(Op::Copy, ty, &[(only.at, 1)])
    }

    fn call(&mut self, index: usize, arguments: &[Expr]) -> Result<Part> {
        let parts = self.expressions(arguments)?;
        let (locals, result) = self.functions[index].clone();
        for (argument, local) in parts.iter().zip(locals) {
            self.write(Op::Copy, argument.width(), local.at, [argument.at, 0, 0], 7);
        }
        self.body.extend([Op::Call as u32, index as u32]);
        let made = self.part(result.ty)?;
        self.write(Op::Copy, made.width(), made.at, [result.at, 0, 0], 7);
        Ok(made)
    }

    fn binary(&mut self, op: Binary, a: Part, b: Part) -> Result<Part> {
        let unsigned = a.ty.scalar == Scalar::Uint;
        let floating = matches!(a.ty.scalar, Scalar::Float | Scalar::Bool);
        let pick = |float, uint, int| if floating { float } else if unsigned { uint } else { int };
        let (test, a, b) = match op {
            Binary::Less => (pick(Op::Less, Op::LessUint, Op::LessInt), a, b),
            Binary::LessEqual => (pick(Op::LessEqual, Op::LessEqualUint, Op::LessEqualInt), a, b),
            Binary::Greater => (pick(Op::Less, Op::LessUint, Op::LessInt), b, a),
            Binary::GreaterEqual => (pick(Op::LessEqual, Op::LessEqualUint, Op::LessEqualInt), b, a),
            Binary::Equal => (pick(Op::Equal, Op::BitEqual, Op::BitEqual), a, b),
            Binary::NotEqual => (pick(Op::NotEqual, Op::BitNotEqual, Op::BitNotEqual), a, b),
            Binary::And => (Op::And, a, b),
            Binary::Or => (Op::Or, a, b),
            _ => {
                let step = match op {
                    Binary::Add => pick(Op::Add, Op::AddInt, Op::AddInt),
                    Binary::Subtract => pick(Op::Subtract, Op::SubtractInt, Op::SubtractInt),
                    Binary::Multiply if (a.ty.is_matrix() || b.ty.is_matrix()) && !a.ty.is_scalar() && !b.ty.is_scalar() => {
                        return self.product(a, b);
                    }
                    Binary::Multiply => pick(Op::Multiply, Op::MultiplyInt, Op::MultiplyInt),
                    Binary::Divide => pick(Op::Divide, Op::DivideUint, Op::DivideInt),
                    Binary::Remainder if unsigned => Op::RemainderUint,
                    Binary::Remainder => Op::RemainderInt,
                    Binary::BitAnd => Op::BitAnd,
                    Binary::BitOr => Op::BitOr,
                    Binary::BitXor => Op::BitXor,
                    Binary::ShiftLeft => Op::ShiftLeft,
                    _ if unsigned => Op::ShiftRightUint,
                    _ => Op::ShiftRightInt,
                };
                return self.make(step, &[a, b]);
            }
        };
        self.make_as(test, Type::BOOL, &[(a.at, 1), (b.at, 1)])
    }

    fn product(&mut self, a: Part, b: Part) -> Result<Part> {
        let column = |whole: Part, k: usize| Part { at: whole.at + k * usize::from(whole.ty.size), ty: whole.ty.element() };
        if !a.ty.is_matrix() {
            let sums = (0..usize::from(b.ty.columns)).map(|k| self.dot(a, column(b, k))).collect::<Result<Vec<_>>>()?;
            return self.join(Type::vector(Scalar::Float, b.ty.columns), &sums);
        }
        let mut columns = Vec::new();
        for at in 0..if b.ty.is_matrix() { usize::from(b.ty.columns) } else { 1 } {
            let mut sum = None;
            for k in 0..usize::from(a.ty.columns) {
                let share = self.make(Op::Multiply, &[column(a, k), b.lane(at * usize::from(a.ty.columns) + k)])?;
                sum = Some(match sum {
                    Some(sum) => self.make(Op::Add, &[sum, share])?,
                    None => share,
                });
            }
            columns.extend(sum);
        }
        if b.ty.is_matrix() { self.join(b.ty, &columns) } else { Ok(columns[0]) }
    }

    fn dot(&mut self, a: Part, b: Part) -> Result<Part> {
        self.make_over(Op::Dot, Type::FLOAT, &[a.operand(), b.operand()], a.width())
    }

    fn length(&mut self, a: Part) -> Result<Part> {
        let square = self.dot(a, a)?;
        self.make(Op::Sqrt, &[square])
    }

    fn intrinsic(&mut self, kind: Intrinsic, parts: &[Part]) -> Result<Part> {
        use Intrinsic as I;
        let a = parts[0];
        let b = parts.get(1).copied().unwrap_or(a);
        let (integer, unsigned) = (a.ty.scalar != Scalar::Float, a.ty.scalar == Scalar::Uint);
        let pick = |float, uint, int| if !integer { float } else if unsigned { uint } else { int };
        let op = match kind {
            I::Abs if unsigned => return Ok(a),
            I::Abs => pick(Op::Abs, Op::AbsInt, Op::AbsInt),
            I::Min => pick(Op::Min, Op::MinUint, Op::MinInt),
            I::Max => pick(Op::Max, Op::MaxUint, Op::MaxInt),
            I::Clamp if integer => {
                let low = self.make(pick(Op::Max, Op::MaxUint, Op::MaxInt), &[a, b])?;
                return self.make(pick(Op::Min, Op::MinUint, Op::MinInt), &[low, parts[2]]);
            }
            I::Clamp => Op::Clamp,
            I::Sign => Op::Sign,
            I::Floor => Op::Floor,
            I::Ceil => Op::Ceil,
            I::Round => Op::Round,
            I::Trunc => Op::Trunc,
            I::Sqrt => Op::Sqrt,
            I::Exp => Op::Exp,
            I::Exp2 => Op::Exp2,
            I::Log => Op::Log,
            I::Log2 => Op::Log2,
            I::Sin => Op::Sin,
            I::Cos => Op::Cos,
            I::Tan => Op::Tan,
            I::Asin => Op::Asin,
            I::Acos => Op::Acos,
            I::Atan => Op::Atan,
            I::Sinh => Op::Sinh,
            I::Cosh => Op::Cosh,
            I::Tanh => Op::Tanh,
            I::Dfdx => Op::Dfdx,
            I::Dfdy => Op::Dfdy,
            I::Pow => Op::Pow,
            I::Atan2 => Op::Atan2,
            I::Mix => Op::Mix,
            I::Fma => Op::Fma,
            I::Smoothstep => Op::Smoothstep,
            I::Fract => {
                let whole = self.make(Op::Floor, &[a])?;
                return self.make(Op::Subtract, &[a, whole]);
            }
            I::Rsqrt => {
                let (one, root) = (self.value(1.)?, self.make(Op::Sqrt, &[a])?);
                return self.make(Op::Divide, &[one, root]);
            }
            I::Saturate => {
                let (zero, one) = (self.value(0.)?, self.value(1.)?);
                return self.make(Op::Clamp, &[a, zero, one]);
            }
            I::Radians | I::Degrees => {
                let by = self.value(if kind == I::Radians { 0.017453292 } else { 57.29578 })?;
                return self.make(Op::Multiply, &[a, by]);
            }
            I::Fwidth => {
                let across = self.make(Op::Dfdx, &[a])?;
                let across = self.make(Op::Abs, &[across])?;
                let down = self.make(Op::Dfdy, &[a])?;
                let down = self.make(Op::Abs, &[down])?;
                return self.make(Op::Add, &[across, down]);
            }
            I::Fmod | I::Mod => {
                let share = self.make(Op::Divide, &[a, b])?;
                let whole = self.make(if kind == I::Fmod { Op::Trunc } else { Op::Floor }, &[share])?;
                let taken = self.make(Op::Multiply, &[b, whole])?;
                return self.make(Op::Subtract, &[a, taken]);
            }
            I::Step => {
                let below = self.make(Op::Less, &[b, a])?;
                return self.make(Op::Not, &[below]);
            }
            I::Length => return self.length(a),
            I::Dot => return self.dot(a, b),
            I::Distance => {
                let between = self.make(Op::Subtract, &[a, b])?;
                return self.length(between);
            }
            I::Normalize => {
                let (one, length) = (self.value(1.)?, self.length(a)?);
                let by = self.make(Op::Divide, &[one, length])?;
                return self.make(Op::Multiply, &[a, by]);
            }
            I::Cross => {
                let lanes = [(1, 2), (2, 0), (0, 1)].map(|(i, j)| {
                    let (x, y) = (self.make(Op::Multiply, &[a.lane(i), b.lane(j)])?, self.make(Op::Multiply, &[a.lane(j), b.lane(i)])?);
                    self.make(Op::Subtract, &[x, y])
                });
                let lanes = lanes.into_iter().collect::<Result<Vec<_>>>()?;
                return self.join(Type::FLOAT3, &lanes);
            }
            I::Reflect => {
                let (two, along) = (self.value(2.)?, self.dot(b, a)?);
                let share = self.make(Op::Multiply, &[two, along])?;
                let taken = self.make(Op::Multiply, &[share, b])?;
                return self.make(Op::Subtract, &[a, taken]);
            }
            I::Faceforward => {
                let (along, zero) = (self.dot(parts[2], b)?, self.value(0.)?);
                let faces = self.make_as(Op::Less, Type::BOOL, &[(along.at, 1), (zero.at, 1)])?;
                let (one, other) = (self.value(1.)?, self.value(-1.)?);
                let flip = self.make_as(Op::Select, Type::FLOAT, &[(one.at, 1), (other.at, 1), (faces.at, 1)])?;
                return self.make(Op::Multiply, &[a, flip]);
            }
            I::Refract => return self.refract(a, b, parts[2]),
            I::Transpose => {
                let size = usize::from(a.ty.size);
                let lanes: Vec<_> = (0..size * size).map(|i| a.lane(i % size * size + i / size)).collect();
                return self.join(a.ty, &lanes);
            }
            I::Determinant => {
                let size = usize::from(a.ty.size);
                let columns: Vec<Vec<_>> = (0..size).map(|column| (0..size).map(|i| a.lane(column * size + i)).collect()).collect();
                return self.determinant(&columns);
            }
        };
        self.make(op, parts)
    }

    fn refract(&mut self, a: Part, normal: Part, ratio: Part) -> Result<Part> {
        let (one, zero, along) = (self.value(1.)?, self.value(0.)?, self.dot(normal, a)?);
        let square = self.make(Op::Multiply, &[ratio, ratio])?;
        let across = self.make(Op::Multiply, &[along, along])?;
        let across = self.make(Op::Subtract, &[one, across])?;
        let bend = self.make(Op::Multiply, &[square, across])?;
        let rest = self.make(Op::Subtract, &[one, bend])?;
        let share = self.make(Op::Multiply, &[ratio, along])?;
        let root = self.make(Op::Sqrt, &[rest])?;
        let share = self.make(Op::Add, &[share, root])?;
        let straight = self.make(Op::Multiply, &[ratio, a])?;
        let turned = self.make(Op::Multiply, &[share, normal])?;
        let bent = self.make(Op::Subtract, &[straight, turned])?;
        let inside = self.make_as(Op::Less, Type::BOOL, &[(rest.at, 1), (zero.at, 1)])?;
        self.make_as(Op::Select, a.ty, &[(zero.at, 1), bent.operand(), (inside.at, 1)])
    }

    fn determinant(&mut self, columns: &[Vec<Part>]) -> Result<Part> {
        if let [column] = columns {
            return Ok(column[0]);
        }
        let mut sum = columns[0][0];
        for row in 0..columns.len() {
            let rest: Vec<Vec<_>> = columns[1..]
                .iter()
                .map(|column| column.iter().enumerate().filter(|&(i, _)| i != row).map(|(_, &part)| part).collect())
                .collect();
            let minor = self.determinant(&rest)?;
            let share = self.make(Op::Multiply, &[columns[0][row], minor])?;
            sum = match row {
                0 => share,
                _ => self.make(if row % 2 == 0 { Op::Add } else { Op::Subtract }, &[sum, share])?,
            };
        }
        Ok(sum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(value: Expr) -> Vec<u32> {
        let body = vec![Stmt::Result(Some(value))];
        let function = Function { parameters: 0, locals: vec![], returns: Type::FLOAT4, body };
        Program { kind: Kind::Layer, globals: vec![], global_values: vec![], functions: vec![function] }.words().unwrap()
    }

    #[test]
    fn a_steady_color_is_made_once_before_the_pixels() {
        let shown = words(Expr::Construct(Type::FLOAT4, vec![Expr::Float(1.), Expr::Float(0.), Expr::Float(0.), Expr::Float(1.)]));
        let (one, copy) = (1_f32.to_bits(), 0x10001);
        assert_eq!(shown[..5], [1, 54, 44, 4, 1]);
        assert_eq!(shown[5..15], [0x10000, 48, 0, 0, 0, 0x10000, 49, one, 0, 0]);
        assert_eq!(shown[15..35], [copy, 50, 49, 0, 0, copy, 51, 48, 0, 0, copy, 52, 48, 0, 0, copy, 53, 49, 0, 0]);
        assert_eq!(shown[35..], [Op::End as u32, 0x40001, 44, 48, 0, 0, 0x40702, 44, 50, 0, 0, Op::Done as u32, Op::End as u32]);
    }

    #[test]
    fn a_sampled_layer_reads_the_place_of_each_pixel() {
        let shown = words(Expr::Sample(Image::Layer, Box::new(Expr::Input(Input::Position)), None));
        assert_eq!(shown[..12], [1, 53, 44, 4, 1, 0x10000, 48, 0, 0, 0, Op::End as u32, 0x40001]);
        assert_eq!(shown[16..21], [0x4070e, 49, 0, 0, 0]);
        assert_eq!(Op::Smoothstep as u32, 88);
    }
}
