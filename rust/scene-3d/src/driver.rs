use super::*;
use loom_raster_3d::Light;
pub struct Driver {
    pub scene: Scene,
    pub camera: GameCamera,
    pub config: Config,
    pub budget: TickBudget,
    pub pointer: Pointer,
    pub navigation: Navigation,
    pub phases: Phases,
    pub light: Light,
    pub time: f64,
    pub paused: bool,
    pub ticking: bool,
    pub wind: V,
    pub shadows: bool,
    last_tick: f64,
    limit: f64,
}
pub struct Frame<'a> {
    pub snapshot: Snapshot<'a>,
    pub projection: Projection,
    pub light: &'a Light,
    pub tick: Option<f64>,
    pub lively: bool,
}
impl Driver {
    pub const MAX_SCENES: usize = 4;
    pub fn new(trust: Trust) -> Self {
        Self {
            scene: Scene::new(trust),
            camera: GameCamera::default(),
            config: Config::default(),
            budget: TickBudget::new(trust, f64::NAN),
            pointer: Pointer::default(),
            navigation: Navigation::default(),
            phases: Phases::default(),
            light: Light::default(),
            time: 0.,
            paused: false,
            ticking: true,
            wind: [0.; 3],
            shadows: true,
            last_tick: 0.,
            limit: trust.limits().ticks as f64,
        }
    }
    pub fn frame(
        &mut self,
        elapsed: f64,
        size: [f32; 2],
        commands: &[Command],
        physics: &mut impl Physics,
        poses: &mut impl ModelPoses,
    ) -> Frame<'_> {
        let step = if self.paused || !elapsed.is_finite() {
            0.
        } else {
            elapsed.clamp(0., 0.1)
        };
        self.time += step;
        let snapshot = self
            .scene
            .evaluate(self.time, step as f32, commands, physics, poses);
        let c = self.config.effective(60.);
        let camera = self.camera.look(&snapshot, step, None);
        let projection = camera.project(size);
        self.phases
            .advance(self.time, self.wind, c.gust, c.atmosphere.velocity);
        let active = snapshot.lighting(&mut self.light, c.linear);
        c.atmosphere.configure(&mut self.light, &self.phases);
        self.light.fog = c.fog;
        self.light.fog_color = rgb(c.fog_color.unwrap_or(c.background));
        self.light.projection = (active && self.shadows)
            .then(|| projection.shadow(self.light.towards_sun.map(|x| -x), c.fog.map(|f| f[1])));
        let interval = [self.limit, c.tick_fps]
            .into_iter()
            .filter(|v| *v > 0.)
            .reduce(f64::min)
            .map_or(0., |r| 1. / r * 0.999);
        let elapsed = self.time - self.last_tick;
        let tick = if !self.paused && self.ticking && elapsed >= interval {
            self.last_tick = self.time;
            Some((elapsed.min(0.25) * 10000.).round() / 10000.)
        } else {
            None
        };
        let lively = snapshot.moving
            || snapshot.tweening
            || !self.camera.settled
            || snapshot.emitters().any(|(_, e)| e.active());
        Frame {
            snapshot,
            light: &self.light,
            projection,
            tick,
            lively,
        }
    }
}
