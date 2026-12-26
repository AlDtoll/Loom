#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settle {
    pub from: f64,
    pub to: f64,
    pub begin: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct StepRelease {
    pub from: f64,
    pub index: usize,
    pub changes: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lens {
    Unchanged,
    Remove,
    Update,
}

#[derive(Debug, Default)]
pub struct StepSlider {
    pub current: usize,
    settle: Option<Settle>,
    press: Option<(f64, bool)>,
    committed: Option<(usize, f64)>,
    reported: Option<usize>,
    host_current: usize,
    count: usize,
    shown: bool,
}

impl StepSlider {
    pub fn index(value: f64, count: usize) -> usize {
        if !value.is_finite() || count == 0 {
            0
        } else {
            (value.round() as usize).min(count - 1)
        }
    }
    pub fn target(&self) -> f64 {
        self.press.map_or(self.current as f64, |p| p.0)
    }
    pub fn held_until(&self) -> Option<f64> {
        self.committed.map(|p| p.1)
    }
    pub fn lifted(&self) -> bool {
        self.press.is_some_and(|p| p.1)
    }
    pub fn tracking(&self) -> bool {
        self.press.is_some()
    }
    pub fn lens(
        &self,
        installed: bool,
        reduce_motion: bool,
        enabled: impl FnOnce() -> bool,
    ) -> Lens {
        if reduce_motion {
            Lens::Remove
        } else if !self.lifted() && !installed {
            Lens::Unchanged
        } else if self.count > 0 && enabled() {
            Lens::Update
        } else {
            Lens::Remove
        }
    }

    pub fn show(&mut self, value: f64, count: usize, changed: bool, time: f64) -> bool {
        self.count = count;
        self.host_current = Self::index(value, count);
        let mut next = self.host_current;
        if let Some((value, until)) = self.committed {
            if self.host_current == value || time > until || value >= count {
                self.committed = None;
            } else {
                next = value;
            }
        }
        if self.committed.is_none() && !self.tracking() {
            self.reported = None;
        }
        if !changed && next == self.current && self.shown {
            return false;
        }
        self.shown = true;
        self.current = next;
        if !self.tracking() {
            self.settle = None;
        }
        true
    }

    pub fn position(&self, time: f64, progress: impl FnOnce(f64) -> f64) -> f64 {
        self.settle.map_or_else(
            || self.target(),
            |s| s.from + (s.to - s.from) * progress(time - s.begin),
        )
    }

    pub fn settle(&self, time: f64) -> Option<Settle> {
        self.settle.filter(|s| time < s.begin + 0.35)
    }

    pub fn press(
        &mut self,
        position: f64,
        inside: bool,
        lifts: bool,
        reduce_motion: bool,
        time: f64,
        progress: impl FnOnce(f64) -> f64,
    ) -> Option<f64> {
        if self.count == 0 || !inside {
            return None;
        }
        let from = self.position(time, progress);
        self.committed = None;
        self.press = Some((position, lifts && !reduce_motion));
        self.current = Self::index(self.target(), self.count);
        self.move_from(from, reduce_motion, time);
        Some(from)
    }
    pub fn drag(&mut self, position: f64) -> bool {
        let Some(press) = &mut self.press else {
            return false;
        };
        if self.count == 0 {
            return false;
        }
        self.settle = None;
        press.0 = position;
        self.current = Self::index(self.target(), self.count);
        true
    }
    pub fn release(
        &mut self,
        reduce_motion: bool,
        time: f64,
        progress: impl FnOnce(f64) -> f64,
    ) -> Option<StepRelease> {
        self.press?;
        if self.count == 0 {
            self.cancel();
            return None;
        }
        let from = self.position(time, progress);
        self.current = Self::index(self.target(), self.count);
        self.press = None;
        self.move_from(from, reduce_motion, time);
        let changes = self.host_current != self.current
            || self.reported.unwrap_or(self.current) != self.current;
        self.committed = changes.then_some((self.current, time + 0.42 + 1.));
        Some(StepRelease {
            from,
            index: self.current,
            changes,
        })
    }
    fn move_from(&mut self, from: f64, reduce_motion: bool, time: f64) {
        let to = self.target();
        self.settle = ((from - to).abs() > 0.001 && !reduce_motion).then_some(Settle {
            from,
            to,
            begin: time,
        });
    }
    pub fn cancel(&mut self) -> bool {
        if self.press.take().is_none() {
            return false;
        }
        self.current = self.host_current;
        self.settle = None;
        true
    }
    pub fn drop_commit(&mut self) {
        self.committed = None;
    }
    pub fn report(&mut self, index: usize) {
        self.reported = Some(index);
    }
    pub fn step(&mut self, delta: isize) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let next = self
            .current
            .saturating_add_signed(delta)
            .min(self.count - 1);
        if next == self.current {
            return None;
        }
        self.committed = None;
        self.current = next;
        self.settle = None;
        Some(next)
    }
}
