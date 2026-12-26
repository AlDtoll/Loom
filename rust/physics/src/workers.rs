use crate::coloring::ContactColoring;
use crate::math::F4;
use crate::world_types::BodyState;
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread;

#[derive(Debug)]
pub struct AtomicF4([AtomicU32; 4]);

impl Default for AtomicF4 {
    #[inline(always)]
    fn default() -> Self {
        Self::from_f4(F4::ZERO)
    }
}

impl AtomicF4 {
    #[inline(always)]
    pub fn from_f4(v: F4) -> Self {
        Self([
            AtomicU32::new(v.0[0].to_bits()),
            AtomicU32::new(v.0[1].to_bits()),
            AtomicU32::new(v.0[2].to_bits()),
            AtomicU32::new(v.0[3].to_bits()),
        ])
    }

    #[inline(always)]
    pub fn load(&self) -> F4 {
        F4([
            f32::from_bits(self.0[0].load(Ordering::Relaxed)),
            f32::from_bits(self.0[1].load(Ordering::Relaxed)),
            f32::from_bits(self.0[2].load(Ordering::Relaxed)),
            f32::from_bits(self.0[3].load(Ordering::Relaxed)),
        ])
    }

    #[inline(always)]
    pub fn store(&self, v: F4) {
        self.0[0].store(v.0[0].to_bits(), Ordering::Relaxed);
        self.0[1].store(v.0[1].to_bits(), Ordering::Relaxed);
        self.0[2].store(v.0[2].to_bits(), Ordering::Relaxed);
        self.0[3].store(v.0[3].to_bits(), Ordering::Relaxed);
    }
}

#[derive(Debug)]
pub struct AtomicBodyState {
    pub v4: AtomicF4,
    pub w4: AtomicF4,
    pub dp4: AtomicF4,
    pub dq: AtomicF4,
}

impl Default for AtomicBodyState {
    fn default() -> Self {
        Self::from_state(BodyState::default())
    }
}

impl AtomicBodyState {
    #[inline(always)]
    pub fn from_state(s: BodyState) -> Self {
        Self {
            v4: AtomicF4::from_f4(s.v4),
            w4: AtomicF4::from_f4(s.w4),
            dp4: AtomicF4::from_f4(s.dp4),
            dq: AtomicF4::from_f4(s.dq),
        }
    }

    #[inline(always)]
    pub fn store_state(&self, s: BodyState) {
        self.v4.store(s.v4);
        self.w4.store(s.w4);
        self.dp4.store(s.dp4);
        self.dq.store(s.dq);
    }

    #[inline(always)]
    pub fn load_state(&self) -> BodyState {
        BodyState {
            v4: self.v4.load(),
            w4: self.w4.load(),
            dp4: self.dp4.load(),
            dq: self.dq.load(),
        }
    }
}

pub fn default_max_workers() -> usize {
    let cores = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    (cores / 2).clamp(1, 6)
}

pub struct StageSync {
    next: AtomicI32,
    completed: AtomicI32,
}

impl StageSync {
    pub const fn new() -> Self {
        Self {
            next: AtomicI32::new(0),
            completed: AtomicI32::new(0),
        }
    }

    pub fn reset(&self) {
        self.next.store(0, Ordering::Release);
        self.completed.store(0, Ordering::Release);
    }

    #[inline(always)]
    pub fn claim(&self) -> usize {
        self.next.fetch_add(1, Ordering::AcqRel) as usize
    }

    #[inline(always)]
    pub fn barrier(&self, target: i32) {
        if self.completed.fetch_add(1, Ordering::AcqRel) == target - 1 {
            return;
        }
        let mut spins = 0;
        while self.completed.load(Ordering::Acquire) < target {
            spins += 1;
            if spins < 256 {
                std::hint::spin_loop();
            } else {
                thread::yield_now();
            }
        }
    }
}

impl Default for StageSync {
    fn default() -> Self {
        Self::new()
    }
}

pub struct StageRunner<'a> {
    pub sync: &'a StageSync,
    pub worker: usize,
    pub workers: usize,
    pub target: i32,
}

impl<'a> StageRunner<'a> {
    #[inline(always)]
    pub fn new(sync: &'a StageSync, worker: usize, workers: usize) -> Self {
        Self {
            sync,
            worker,
            workers,
            target: 0,
        }
    }

    #[inline(always)]
    pub fn parallel<F: FnMut(usize, usize)>(&mut self, n: usize, block: usize, mut work: F) {
        if self.workers == 1 {
            if n > 0 {
                work(0, n);
            }
            return;
        }
        let blocks = n.div_ceil(block);
        let mut b = self.worker;
        while b < blocks {
            work(b * block, n.min((b + 1) * block));
            b += self.workers;
        }
        self.target += self.workers as i32;
        self.sync.barrier(self.target);
    }

    #[inline(always)]
    pub fn serial<F: FnOnce()>(&mut self, work: F) {
        if self.worker == 0 {
            work();
        }
        if self.workers > 1 {
            self.target += self.workers as i32;
            self.sync.barrier(self.target);
        }
    }

    #[inline(always)]
    pub fn distribute<F: FnMut(usize, usize)>(&self, n: usize, block: usize, mut work: F) {
        let blocks = n.div_ceil(block);
        loop {
            let b = self.sync.claim();
            if b >= blocks {
                return;
            }
            work(b * block, n.min((b + 1) * block));
        }
    }

    #[inline(always)]
    pub fn colors<FS: FnOnce(), FB: FnMut(usize)>(
        &mut self,
        coloring: &ContactColoring,
        blocks_per_worker: usize,
        serial_first: FS,
        mut body: FB,
    ) {
        let overflow = coloring.bundles_of(ContactColoring::OVERFLOW);
        self.serial(|| {
            serial_first();
            for k in overflow.clone() {
                body(k);
            }
        });
        if self.workers == 1 {
            for k in 0..overflow.start {
                body(k);
            }
            return;
        }
        for color in 0..ContactColoring::OVERFLOW {
            let own = coloring.bundles_of(color);
            if own.is_empty() {
                continue;
            }
            let blocks = self.workers * blocks_per_worker;
            let count = own.len();
            let block = 4.max(count.div_ceil(blocks));
            self.parallel(count, block, |a, b| {
                for k in (own.start + a)..(own.start + b) {
                    body(k);
                }
            });
        }
    }
}

struct PoolShared<J> {
    control: Mutex<(usize, usize, bool)>,
    wake: Condvar,
    stages: StageSync,
    exited: AtomicI32,
    gen_atomic: AtomicUsize,
    active_atomic: AtomicUsize,
    payload: RwLock<Option<J>>,
    job: fn(usize, usize, &StageSync, &J),
}

pub struct ThreadPool<J: Send + Sync + 'static> {
    max_workers: usize,
    run_lock: Mutex<()>,
    started: Mutex<bool>,
    shared: Arc<PoolShared<J>>,
}

impl<J: Send + Sync + 'static> ThreadPool<J> {
    pub fn new(job: fn(usize, usize, &StageSync, &J)) -> Self {
        let max_workers = default_max_workers();
        let shared = Arc::new(PoolShared {
            control: Mutex::new((0, 0, false)),
            wake: Condvar::new(),
            stages: StageSync::new(),
            exited: AtomicI32::new(0),
            gen_atomic: AtomicUsize::new(0),
            active_atomic: AtomicUsize::new(0),
            payload: RwLock::new(None),
            job,
        });
        Self {
            max_workers,
            run_lock: Mutex::new(()),
            started: Mutex::new(false),
            shared,
        }
    }

    #[inline(always)]
    pub fn max_workers(&self) -> usize {
        self.max_workers
    }

    fn start_if_needed(&self) {
        let mut started = self.started.lock().unwrap();
        if *started || self.max_workers <= 1 {
            return;
        }
        *started = true;
        for worker_id in 1..self.max_workers {
            let shared = Arc::clone(&self.shared);
            let _ = thread::Builder::new()
                .name(format!("loom-physics-{worker_id}"))
                .stack_size(1 << 20)
                .spawn(move || {
                    let mut seen_gen = 0usize;
                    loop {
                        let active;
                        let mut spins = 0u32;
                        loop {
                            let cur = shared.gen_atomic.load(Ordering::Acquire);
                            if cur != seen_gen {
                                seen_gen = cur;
                                active = shared.active_atomic.load(Ordering::Acquire);
                                break;
                            }
                            spins += 1;
                            if spins < 512 {
                                std::hint::spin_loop();
                            } else {
                                let mut guard = shared.control.lock().unwrap();
                                while guard.0 == seen_gen && !guard.2 {
                                    guard = shared.wake.wait(guard).unwrap();
                                }
                                if guard.2 {
                                    return;
                                }
                                seen_gen = guard.0;
                                active = guard.1;
                                break;
                            }
                        }
                        if worker_id < active {
                            let payload_guard = shared.payload.read().unwrap();
                            if let Some(ref payload) = *payload_guard {
                                (shared.job)(worker_id, active, &shared.stages, payload);
                            }
                            drop(payload_guard);
                            shared.exited.fetch_add(1, Ordering::AcqRel);
                        }
                    }
                });
        }
    }

    pub fn run(&self, requested: usize, payload: J) -> J {
        let workers = requested.min(self.max_workers).max(1);
        if workers <= 1 {
            let sync = StageSync::new();
            (self.shared.job)(0, 1, &sync, &payload);
            return payload;
        }
        let _run_guard = self.run_lock.lock().unwrap();
        self.start_if_needed();
        {
            let mut slot = self.shared.payload.write().unwrap();
            *slot = Some(payload);
        }
        self.shared.stages.reset();
        self.shared.exited.store(0, Ordering::Release);
        {
            let mut ctrl = self.shared.control.lock().unwrap();
            ctrl.0 = ctrl.0.wrapping_add(1);
            ctrl.1 = workers;
            self.shared.active_atomic.store(workers, Ordering::Release);
            self.shared.gen_atomic.store(ctrl.0, Ordering::Release);
            self.shared.wake.notify_all();
        }
        {
            let payload_guard = self.shared.payload.read().unwrap();
            if let Some(ref p) = *payload_guard {
                (self.shared.job)(0, workers, &self.shared.stages, p);
            }
        }
        let target = (workers - 1) as i32;
        let mut spins = 0u32;
        while self.shared.exited.load(Ordering::Acquire) < target {
            spins += 1;
            if spins < 256 {
                std::hint::spin_loop();
            } else {
                thread::yield_now();
            }
        }
        let mut slot = self.shared.payload.write().unwrap();
        slot.take().unwrap()
    }
}

impl<J: Send + Sync + 'static> Drop for ThreadPool<J> {
    fn drop(&mut self) {
        let mut ctrl = self.shared.control.lock().unwrap();
        ctrl.2 = true;
        self.shared.wake.notify_all();
    }
}
