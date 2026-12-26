use super::*;
use loom_game::{NavShape, Point};

#[derive(Debug, PartialEq)]
pub enum GameAnswer {
    Path(Vec<[f64; 3]>),
    Point([f64; 3]),
    Grid(GridAnswer),
}

fn number(values: Values<'_>, value: Value) -> Option<f32> {
    values
        .double(value)
        .filter(|x| x.is_finite())
        .map(|x| scalar(x, 0.))
}

fn point(values: Values<'_>, value: Value) -> Option<Point> {
    let Value::List(r) = value else { return None };
    let l = values.list(r).ok()?;
    if !(2..=3).contains(&l.len()) {
        return None;
    }
    Some([number(values, l[0])?, number(values, *l.last()?)?])
}

fn shape(values: Values<'_>, value: Value) -> Option<NavShape> {
    if let Value::List(r) = value {
        let l = values.list(r).ok()?;
        let n = |i| l.get(i).and_then(|&v| number(values, v));
        return match l.len() {
            3 => NavShape::circle(n(0)?, n(1)?, n(2)?),
            4 | 5 => NavShape::rectangle(
                n(0)?,
                n(1)?,
                n(2)?,
                n(3)?,
                if l.len() == 5 { n(4)? } else { 0. },
            ),
            _ => None,
        };
    }
    let r = Record::new(values, value);
    let n = |a, b| {
        r.get(a)
            .or_else(|| r.get(b))
            .and_then(|v| number(values, v))
    };
    let x = n("x", "x")?;
    let z = n("z", "z")?;
    if let Some(radius) = n("r", "radius") {
        return NavShape::circle(x, z, radius);
    }
    NavShape::rectangle(
        x,
        z,
        n("w", "width")?,
        n("d", "depth")?,
        n("rot", "rotation").unwrap_or(0.),
    )
}

#[derive(Default)]
pub(super) struct GridSources {
    names: HashMap<usize, String>,
    indices: HashMap<String, usize>,
    pub grids: NavGrids,
    prepared: HashMap<Id, usize>,
}
impl GridSources {
    pub fn reset(&mut self) {
        self.names.clear();
        self.indices.clear();
        self.prepared.clear();
    }
    pub fn track(&mut self, i: usize, props: &[EvaluatedProperty], node: Record<'_>) {
        if let Some(old) = self.names.remove(&i) {
            self.indices.remove(&old);
        }
        self.prepared.retain(|_, index| *index != i);
        if node.text("kind") != Some("navgrid") {
            return;
        }
        let Value::String(label) = property(props, 48) else {
            return;
        };
        if let Ok(name) = node.values.string(label) {
            self.names.insert(i, name.into());
            self.indices.insert(name.into(), i);
        }
    }
}
impl DocumentScene {
    pub fn query(
        &mut self,
        session: &Session<'_>,
        session_id: u64,
        name: &str,
        args: &[Value],
        now: f64,
    ) -> Option<GameAnswer> {
        let (s, _, rev) = self.stamp?;
        if s != session_id || rev != session.revision() {
            return None;
        }
        if matches!(name, "g3d.navPath" | "g3d.navNearest") {
            self.driver
                .scene
                .update_navigation(&mut self.driver.navigation);
        }
        let values = session.values();
        let n = |i| args.get(i).and_then(|&v| number(values, v));
        let pos = |i| Some([n(i)?, n(i + 1)?, n(i + 2)?]);
        match name {
            "g3d.navNearest" => {
                return self
                    .driver
                    .navigation
                    .nearest(pos(0)?)
                    .map(GameAnswer::Point);
            }
            "g3d.navPath" => {
                return self
                    .driver
                    .navigation
                    .path(pos(0)?, pos(3)?)
                    .map(|path| GameAnswer::Path(path.iter().copied().map(rounded).collect()));
            }
            "g3d.path" | "g3d.reachable" | "g3d.nearestFree" => (),
            _ => return None,
        }
        let Value::String(label) = *args.first()? else {
            return None;
        };
        let limits = self.trust.navigation_limits();
        if !self.grid_sources.grids.admit(limits, now) {
            return None;
        }
        let i = *self.grid_sources.indices.get(values.string(label).ok()?)?;
        let instance = session.instances().get(i)?;
        let id = self.driver.scene.authored(instance.identity.0)?;
        if !self.grid_sources.prepared.contains_key(&id) || !self.grid_sources.grids.contains(id) {
            let props = instance.properties.slice(session.properties())?;
            let node = Record::new(values, property(props, key::NODE3D));
            let r = Record::new(values, node.get("navgrid")?);
            let origin = r
                .get("origin")
                .and_then(|v| point(values, v))
                .unwrap_or([0.; 2]);
            let size = point(values, r.get("size")?)?;
            let cell = r.float("cell", 0.5).clamp(0.05, 10.);
            let shapes = |name, cap| {
                r.list(name)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|&v| shape(values, v))
                    .take(cap)
                    .collect::<Vec<_>>()
            };
            let blocked = shapes("blocked", limits.shapes);
            let open = shapes("open", limits.shapes - blocked.len());
            if !self
                .grid_sources
                .grids
                .configure(id, self.trust, origin, size, cell, &blocked, &open)
            {
                return None;
            }
            self.grid_sources
                .prepared
                .retain(|id, _| self.grid_sources.grids.contains(*id));
            self.grid_sources.prepared.insert(id, i);
        }
        let p = |i| args.get(i).and_then(|&v| point(values, v));
        let (query, radius) = match name {
            "g3d.path" => (GridQuery::Path(p(1)?, p(2)?), 3),
            "g3d.reachable" => (GridQuery::Reachable(p(1)?, p(2)?), 3),
            _ => (GridQuery::NearestFree(p(1)?), 2),
        };
        self.grid_sources
            .grids
            .answer(id, limits, query, n(radius).unwrap_or(0.))
            .map(GameAnswer::Grid)
    }
}
