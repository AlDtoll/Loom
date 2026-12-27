use super::{Kind, Machine, Programs};
use loom_runtime::{
    display::{SceneShader, ShaderTexture, TextureWrap},
    session::Session,
};
use loom_shader_program::{Binary, Expr, Image, Input, Intrinsic, PathStep, Program, Scalar, Stmt, Type};
use std::sync::Arc;

struct Coster<'a> {
    program: &'a Program,
    globals: Vec<bool>,
    functions: Vec<u64>,
    locals: &'a [Type],
    returns: Type,
}

impl<'a> Coster<'a> {
    fn cost(program: &'a Program) -> u64 {
        let mut me = Self {
            program,
            globals: Vec::with_capacity(program.globals.len()),
            functions: Vec::with_capacity(program.functions.len()),
            locals: &[],
            returns: Type::FLOAT4,
        };
        for (&ty, values) in program.globals.iter().zip(&program.global_values) {
            let mut steady = true;
            for value in values {
                let (_, s, _) = me.expr(value);
                steady &= s;
            }
            let _ = ty;
            me.globals.push(steady);
        }
        for f in &program.functions {
            me.locals = &f.locals;
            me.returns = f.returns;
            let mut cost = 1u64;
            for local in &f.locals[f.parameters..] {
                cost = cost.saturating_add(local.components() as u64);
            }
            cost = cost.saturating_add(f.returns.components() as u64);
            cost = cost.saturating_add(me.block(&f.body));
            me.functions.push(cost);
        }
        me.functions.last().copied().unwrap_or(1)
    }

    fn binary_result(op: Binary, a: Type, b: Type) -> Type {
        match op {
            Binary::Less | Binary::LessEqual | Binary::Greater | Binary::GreaterEqual | Binary::Equal | Binary::NotEqual | Binary::And | Binary::Or => Type::BOOL,
            Binary::Multiply if a.is_matrix() && b.is_matrix() => Type { columns: b.columns, ..a },
            Binary::Multiply if a.is_matrix() && !b.is_scalar() => Type { columns: 1, ..a },
            Binary::Multiply if b.is_matrix() && !a.is_scalar() => Type { size: b.columns, columns: 1, ..b },
            _ if a.components() >= b.components() => a,
            _ => b,
        }
    }

    fn block(&self, body: &[Stmt]) -> u64 {
        let mut cost = 0u64;
        for stmt in body {
            cost = cost.saturating_add(self.stmt(stmt));
        }
        cost
    }

    fn stmt(&self, stmt: &Stmt) -> u64 {
        match stmt {
            Stmt::Assign(slot, path, value) => {
                let mut ty = self.locals.get(*slot).copied().unwrap_or(Type::FLOAT);
                let mut cost = 0u64;
                let mut moving = false;
                let mut lanes: Option<&[u8]> = None;
                for step in path {
                    match step {
                        PathStep::Swizzle(parts) => lanes = Some(parts),
                        PathStep::Index(idx) => {
                            ty = ty.element();
                            if !matches!(idx, Expr::Int(_) | Expr::Uint(_)) {
                                let (c, _, _) = self.expr(idx);
                                cost = cost.saturating_add(c).saturating_add(1);
                                if moving {
                                    cost = cost.saturating_add(1);
                                }
                                moving = true;
                            }
                        }
                    }
                }
                let (vc, _, vty) = self.expr(value);
                cost = cost.saturating_add(vc);
                let op_cost = if moving { 4u64 } else { 1u64 };
                let is_run = lanes.is_none_or(|l| l.windows(2).all(|w| w[0] + 1 == w[1]));
                if is_run {
                    cost = cost.saturating_add(op_cost * vty.components() as u64);
                } else {
                    cost = cost.saturating_add(op_cost * lanes.map_or(0, |l| l.len()) as u64);
                }
                cost
            }
            Stmt::Branch(cond, yes, no) => {
                let (c, _, _) = self.expr(cond);
                c.saturating_add(1)
                    .saturating_add(self.block(yes))
                    .saturating_add(1)
                    .saturating_add(self.block(no))
            }
            Stmt::Loop { count, body, .. } => {
                let once = 1u64.saturating_add(self.block(body));
                once.saturating_mul(*count as u64)
            }
            Stmt::Result(value) => {
                let mut cost = 0u64;
                if let Some(v) = value {
                    let (c, _, vt) = self.expr(v);
                    cost = cost.saturating_add(c).saturating_add(vt.components() as u64);
                }
                cost
            }
            Stmt::Exit | Stmt::Skip => 0,
        }
    }

    fn expr(&self, expr: &Expr) -> (u64, bool, Type) {
        let emit = |op_cost: u64, count: usize, steady: bool| -> u64 {
            if steady { 0 } else { op_cost.saturating_mul(count as u64) }
        };
        match expr {
            Expr::Float(_) => (0, true, Type::FLOAT),
            Expr::Int(_) => (0, true, Type::INT),
            Expr::Uint(_) => (0, true, Type::UINT),
            Expr::Bool(_) => (0, true, Type::BOOL),
            Expr::Local(slot) => (0, false, self.locals.get(*slot).copied().unwrap_or(Type::FLOAT)),
            Expr::Global(i) => (
                0,
                self.globals.get(*i).copied().unwrap_or(false),
                self.program.globals.get(*i).copied().unwrap_or(Type::FLOAT),
            ),
            Expr::Input(i) => (0, !matches!(i, Input::Position | Input::Color), i.ty()),
            Expr::Argument(idx) => {
                if matches!(idx.as_ref(), Expr::Int(_) | Expr::Uint(_)) {
                    (0, true, Type::FLOAT4)
                } else {
                    let (c, _, _) = self.expr(idx);
                    (c.saturating_add(1).saturating_add(4 * 4), false, Type::FLOAT4)
                }
            }
            Expr::Unary(_, a) => {
                let (c, s, ty) = self.expr(a);
                (c.saturating_add(emit(1, ty.components(), s)), s, ty)
            }
            Expr::Binary(op, a, b) => {
                let (ca, sa, ta) = self.expr(a);
                let (cb, sb, tb) = self.expr(b);
                let s = sa && sb;
                let res = Self::binary_result(*op, ta, tb);
                let mut cost = ca.saturating_add(cb);
                if *op == Binary::Multiply && (ta.is_matrix() || tb.is_matrix()) && !ta.is_scalar() && !tb.is_scalar() {
                    if !ta.is_matrix() {
                        cost = cost.saturating_add(emit(1, ta.components() * tb.columns as usize + tb.columns as usize, s));
                    } else {
                        let cols = if tb.is_matrix() { tb.columns as usize } else { 1 };
                        let k = ta.columns as usize;
                        let sz = ta.size as usize;
                        let per_col = k * sz + k.saturating_sub(1) * sz;
                        let join = if tb.is_matrix() { res.components() } else { 0 };
                        cost = cost.saturating_add(emit(1, cols * per_col + join, s));
                    }
                    return (cost, s, res);
                }
                let op_cost = match op {
                    Binary::Divide | Binary::Remainder if ta.scalar != Scalar::Float => 4,
                    _ => 1,
                };
                (cost.saturating_add(emit(op_cost, res.components(), s)), s, res)
            }
            Expr::Select(c, a, b) => {
                let (cc, sc, _) = self.expr(c);
                let (ca, sa, ta) = self.expr(a);
                let (cb, sb, _) = self.expr(b);
                let s = sc && sa && sb;
                (cc.saturating_add(ca).saturating_add(cb).saturating_add(emit(1, ta.components(), s)), s, ta)
            }
            Expr::Call(i, args) => {
                let mut cost = 0u64;
                for arg in args {
                    let (c, _, ty) = self.expr(arg);
                    cost = cost.saturating_add(c).saturating_add(ty.components() as u64);
                }
                let fn_cost = self.functions.get(*i).copied().unwrap_or(0);
                let ret = self.program.functions.get(*i).map_or(Type::FLOAT, |f| f.returns);
                cost = cost.saturating_add(fn_cost).saturating_add(ret.components() as u64);
                (cost, false, ret)
            }
            Expr::Convert(scalar, a) => {
                let (c, s, ta) = self.expr(a);
                let res = Type { scalar: *scalar, ..ta };
                let converts = matches!(
                    (ta.scalar, scalar),
                    (Scalar::Float, Scalar::Int | Scalar::Uint)
                        | (Scalar::Int | Scalar::Uint, Scalar::Float)
                        | (Scalar::Bool, Scalar::Int | Scalar::Uint)
                );
                let extra = if converts { emit(1, res.components(), s) } else { 0 };
                (c.saturating_add(extra), s, res)
            }
            Expr::Swizzle(a, lanes) => {
                let (c, s, ta) = self.expr(a);
                let res = Type { size: lanes.len() as u8, columns: 1, count: 0, ..ta };
                let is_run = lanes.windows(2).all(|w| w[0] + 1 == w[1]);
                let extra = if is_run { 0 } else { emit(1, lanes.len(), s) };
                (c.saturating_add(extra), s, res)
            }
            Expr::Construct(ty, args) => {
                let mut cost = 0u64;
                let mut steady = true;
                let mut total_w = 0usize;
                for arg in args {
                    let (c, s, aty) = self.expr(arg);
                    cost = cost.saturating_add(c);
                    steady &= s;
                    total_w += aty.components();
                }
                let extra = if args.len() == 1 {
                    if total_w == ty.components() {
                        0
                    } else {
                        emit(1, ty.components(), steady)
                    }
                } else {
                    emit(1, total_w, steady)
                };
                (cost.saturating_add(extra), steady, *ty)
            }
            Expr::Index(whole, idx) => {
                let (cw, sw, tw) = self.expr(whole);
                let elem = tw.element();
                if matches!(idx.as_ref(), Expr::Int(_) | Expr::Uint(_)) {
                    (cw, sw, elem)
                } else {
                    let (ci, _, _) = self.expr(idx);
                    (cw.saturating_add(ci).saturating_add(1).saturating_add(4 * elem.components() as u64), false, elem)
                }
            }
            Expr::Sample(_, uv, lod) => {
                let (cu, _, _) = self.expr(uv);
                let cl = lod.as_deref().map_or(0, |e| self.expr(e).0);
                (cu.saturating_add(cl).saturating_add(24 * 4), false, Type::FLOAT4)
            }
            Expr::Intrinsic(k, args) => {
                let mut cost = 0u64;
                let mut steady = true;
                let mut ts = Vec::with_capacity(args.len());
                for arg in args {
                    let (c, s, aty) = self.expr(arg);
                    cost = cost.saturating_add(c);
                    steady &= s;
                    ts.push(aty);
                }
                let res = k.result(&ts).unwrap_or(Type::FLOAT);
                let w = res.components();
                let aw = ts.first().map_or(1, |t| t.components());
                let extra = match k {
                    Intrinsic::Exp
                    | Intrinsic::Exp2
                    | Intrinsic::Log
                    | Intrinsic::Log2
                    | Intrinsic::Sin
                    | Intrinsic::Cos
                    | Intrinsic::Tan
                    | Intrinsic::Asin
                    | Intrinsic::Acos
                    | Intrinsic::Atan
                    | Intrinsic::Sinh
                    | Intrinsic::Cosh
                    | Intrinsic::Tanh
                    | Intrinsic::Pow
                    | Intrinsic::Atan2 => emit(16, w, steady),
                    Intrinsic::Abs if ts[0].scalar == Scalar::Uint => 0,
                    Intrinsic::Clamp if ts[0].scalar != Scalar::Float => emit(1, 2 * w, steady),
                    Intrinsic::Fract | Intrinsic::Rsqrt | Intrinsic::Step => emit(1, 2 * w, steady),
                    Intrinsic::Fwidth => emit(1, 5 * w, steady),
                    Intrinsic::Fmod | Intrinsic::Mod => emit(1, 4 * w, steady),
                    Intrinsic::Length => emit(1, aw + 1, steady),
                    Intrinsic::Distance => emit(1, 2 * aw + 1, steady),
                    Intrinsic::Normalize => emit(1, 2 * aw + 2, steady),
                    Intrinsic::Cross => emit(1, 12, steady),
                    Intrinsic::Reflect => emit(1, 3 * aw + 1, steady),
                    Intrinsic::Faceforward => emit(1, 2 * aw + 2, steady),
                    Intrinsic::Refract => emit(1, 5 * aw + 7, steady),
                    Intrinsic::Determinant => {
                        let ops = match ts[0].size {
                            2 => 3,
                            3 => 14,
                            4 => 63,
                            _ => 1,
                        };
                        emit(1, ops, steady)
                    }
                    _ => emit(1, w, steady),
                };
                (cost.saturating_add(extra), steady, res)
            }
        }
    }
}

fn wrap_turn(wrap: TextureWrap, v: f32) -> f32 {
    match wrap {
        TextureWrap::Clamp | TextureWrap::Zero => v.clamp(-1., 2.),
        TextureWrap::Repeat => v - v.floor(),
        TextureWrap::Mirror => v - 2. * (v / 2.).floor(),
    }
}

fn wrap_place(wrap: TextureWrap, at: i32, side: i32) -> Option<usize> {
    let at = match wrap {
        TextureWrap::Clamp => at.clamp(0, side - 1),
        TextureWrap::Repeat => at.rem_euclid(side),
        TextureWrap::Mirror => {
            let at = at.rem_euclid(2 * side);
            at.min(2 * side - 1 - at)
        }
        TextureWrap::Zero => (0..side).contains(&at).then_some(at)?,
    };
    Some(at as usize)
}

fn texel(tex: &ShaderTexture, x: i32, y: i32) -> [f32; 4] {
    let cols = tex.width as i32;
    let rows = tex.height as i32;
    let value = wrap_place(tex.wrap, x, cols)
        .zip(wrap_place(tex.wrap, y, rows))
        .and_then(|(x, y)| tex.values.get(y * tex.width as usize + x).copied())
        .unwrap_or(0.);
    [value, 0., 0., 1.]
}

fn sample_texture(tex: &ShaderTexture, uv: [f32; 2]) -> [f32; 4] {
    if !uv.iter().all(|v| v.is_finite()) || tex.width == 0 || tex.height == 0 {
        return [0.; 4];
    }
    let x = wrap_turn(tex.wrap, uv[0]) * tex.width as f32;
    let y = wrap_turn(tex.wrap, uv[1]) * tex.height as f32;
    if !tex.linear {
        return texel(tex, x.floor() as i32, y.floor() as i32);
    }
    let (x, y) = (x - 0.5, y - 0.5);
    let (left, top) = (x.floor(), y.floor());
    let (right, below) = (x - left, y - top);
    let row = |ry: i32| -> [f32; 4] {
        let (a, b) = (texel(tex, left as i32, ry), texel(tex, left as i32 + 1, ry));
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * right)
    };
    let (a, b) = (row(top as i32), row(top as i32 + 1));
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * below)
}

#[derive(Default)]
pub struct DocumentFills {
    programs: Programs,
    remaining: usize,
    spent: f64,
}

pub struct FillImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Arc<[u8]>,
}

fn dimensions(size: [f64; 2], scale: f64, cost: f64, work: f64) -> Option<[usize; 2]> {
    let [w, h] = size.map(|n| n * scale);
    if ![w, h, cost].iter().all(|v| v.is_finite() && *v > 0.) || cost > 2e7 {
        return None;
    }
    let fit = (1024. / w.max(h).max(1.))
        .min((work / (cost * (size[0] * size[1] * scale * scale)).max(1.)).sqrt())
        .min(1.);
    let sides = [w, h].map(|n| (n * fit).round().clamp(1., 1024.) as usize);
    ((sides[0].div_ceil(8) * sides[1].div_ceil(2)) as f64 * cost * 16. <= 4e7).then_some(sides)
}

impl DocumentFills {
    pub fn begin(&mut self, session: &Session<'_>) {
        self.programs
            .begin(session.values(), session.document().meta);
        self.spent = 0.;
        self.remaining = 4 * 1024 * 1024;
    }

    pub fn render(
        &mut self,
        session: &Session<'_>,
        shader: &SceneShader,
        size: [f64; 2],
        scale: f64,
    ) -> Option<FillImage> {
        let program = self
            .programs
            .lookup(session.values(), &shader.name, Kind::Fill)?;
        let cost = Coster::cost(&program);
        let machine = Machine::<16>::new(&program).ok()?;
        self.draw(machine, cost, shader, size, scale)
    }
    fn draw(
        &mut self,
        mut machine: Machine<16>,
        raw_cost: u64,
        shader: &SceneShader,
        size: [f64; 2],
        scale: f64,
    ) -> Option<FillImage> {
        let cost = f64::from(raw_cost as f32 / 16.);
        let work = if shader.moving {
            (2e6 - self.spent).max(2e6 / 32.)
        } else {
            2e7
        };
        let [width, height] = dimensions(size, scale, cost, work)?;
        if shader.moving {
            self.spent += cost * (width * height) as f64;
        }
        self.remaining = self.remaining.checked_sub(width * height)?;
        let size = size.map(|x| x as f32);
        let density = [width as f32 / size[0], height as f32 / size[1]];
        if density.iter().any(|d| !d.is_finite() || *d <= 0.) {
            return None;
        }
        machine.set(Input::Size, &size);
        machine.set(Input::Scale, &[density[0]]);
        machine.set(
            Input::TargetSize,
            &[(size[0] * density[0]).ceil(), (size[1] * density[1]).ceil()],
        );
        machine.set(Input::Time, &[shader.seconds]);
        for (i, &arg) in shader.arguments.iter().enumerate() {
            machine.set_argument(i, arg);
        }
        let mut sampler = |image: Image, uv: [f32; 2], _: Option<f32>| match image {
            Image::Input0 => shader.textures[0].as_ref().map_or([0.; 4], |t| sample_texture(t, uv)),
            Image::Input1 => shader.textures[1].as_ref().map_or([0.; 4], |t| sample_texture(t, uv)),
            _ => [0.; 4],
        };
        let mut pixels = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            let py = (y as f32 + 0.5) / density[1];
            for start in (0..width).step_by(16) {
                let count = (width - start).min(16);
                machine.set_lanes(
                    Input::Position,
                    &[
                        std::array::from_fn(|i| ((start + i) as f32 + 0.5) / density[0]),
                        [py; 16],
                    ],
                );
                let lanes = machine.run_with((1 << count) - 1, &mut sampler);
                for i in 0..count {
                    let [r, g, b, a] = lanes.map(|v| (v[i].clamp(0., 1.) * 255.).round() as u8);
                    pixels.extend([r.min(a), g.min(a), b.min(a), a]);
                }
            }
        }
        Some(FillImage {
            width,
            height,
            pixels: pixels.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fills_use_pixel_centers_and_cap_rgb_at_alpha_for_the_last_partial_group() {
        use loom_shader_program::{Expr, Function, Program, Stmt, Type};
        let program = Program {
            kind: Kind::Fill,
            globals: vec![],
            global_values: vec![],
            functions: vec![Function {
                parameters: 0,
                locals: vec![],
                returns: Type::FLOAT4,
                body: vec![Stmt::Result(Some(Expr::Construct(
                    Type::FLOAT4,
                    vec![
                        Expr::Swizzle(Box::new(Expr::Input(Input::Position)), vec![0]),
                        Expr::Float(0.25),
                        Expr::Float(1.),
                        Expr::Float(0.75),
                    ],
                )))],
            }],
        };
        let mut fills = DocumentFills {
            remaining: 1024,
            ..Default::default()
        };
        let shader = SceneShader {
            name: "test".into(),
            arguments: Default::default(),
            seconds: 0.,
            moving: false,
            blurs: Vec::new(),
            starts: Vec::new(),
            columns: 0,
            textures: [None, None],
        };
        let image = fills
            .draw(Machine::new(&program).unwrap(), Coster::cost(&program), &shader, [17., 1.], 1.)
            .unwrap();
        assert_eq!(image.pixels.len(), 17 * 4);
        assert_eq!(&image.pixels[..4], &[128, 64, 191, 191]);
        assert_eq!(&image.pixels[64..], &[191, 64, 191, 191]);
    }
    #[test]
    fn fills_sample_value_textures_through_input_zero() {
        use loom_shader_program::{Expr, Function, Program, Stmt, Type};
        let program = Program {
            kind: Kind::Fill,
            globals: vec![],
            global_values: vec![],
            functions: vec![Function {
                parameters: 0,
                locals: vec![],
                returns: Type::FLOAT4,
                body: vec![Stmt::Result(Some(Expr::Sample(
                    Image::Input0,
                    Box::new(Expr::Construct(
                        Type::FLOAT2,
                        vec![Expr::Float(0.75), Expr::Float(0.5)],
                    )),
                    None,
                )))],
            }],
        };
        let mut fills = DocumentFills {
            remaining: 1024,
            ..Default::default()
        };
        let shader = SceneShader {
            name: "test".into(),
            arguments: Default::default(),
            seconds: 0.,
            moving: false,
            blurs: Vec::new(),
            starts: Vec::new(),
            columns: 0,
            textures: [
                Some(ShaderTexture {
                    width: 2,
                    height: 1,
                    wrap: TextureWrap::Clamp,
                    linear: false,
                    values: Arc::from([0.25_f32, 0.5]),
                }),
                None,
            ],
        };
        let image = fills
            .draw(Machine::new(&program).unwrap(), Coster::cost(&program), &shader, [2., 1.], 1.)
            .unwrap();
        assert_eq!(&image.pixels[..4], &[128, 0, 0, 255]);
    }
    #[test]
    fn document_fill_dimensions_obey_the_side_and_work_limits() {
        assert_eq!(dimensions([336., 212.], 2., 10., 2e7), Some([672, 424]));
        assert_eq!(dimensions([1024., 512.], 2., 1., 2e7), Some([1024, 512]));
        assert_eq!(dimensions([1000., 500.], 1., 160., 2e7), Some([500, 250]));
        assert_eq!(dimensions([1., 1.], 1., 2e7 + 1., 2e7), None);
        assert_eq!(dimensions([f64::INFINITY, 50.], 2., 1., 2e7), None);
        assert_eq!(dimensions([30., 0.], 2., 1., 2e7), None);
    }
}
