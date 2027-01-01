//! `cistern`: a simulated water treatment plant.
//!
//! ```text
//!  river --V-101--> [T-101 raw water] --P-101--+--> [T-201 clear well] --P-301--> town
//!          FT-100                       FT-101 |                         FT-301
//!                                       P-201 chlorine
//! ```
//!
//! Everything here is simulated and simplified: water is incompressible and
//! fully mixed, pumps follow a quadratic curve and start at once, pipes have
//! one loss coefficient. Sizes are invented, not taken from a real plant.
//! What the model keeps strictly is the balance: every litre and every
//! milligram of chlorine is in a tank, or went over the edge, or was
//! delivered, or decayed. [`Plant::water_error`] and
//! [`Plant::chlorine_error`] measure that.
//!
//! Units: metres, seconds, cubic metres, milligrams per litre (which equals
//! grams per cubic metre).

pub mod modbus;

use kit::Rng;

const G: f64 = 9.81;

/// A pump: head `h0 - k q^2`.
#[derive(Clone, Copy, Debug)]
pub struct Curve {
    pub h0: f64,
    pub k: f64,
}

impl Curve {
    /// Flow against a static head through a pipe that loses `loss q^2`.
    /// A check valve stops water from running back.
    pub fn flow(&self, lift: f64, loss: f64) -> f64 {
        ((self.h0 - lift) / (self.k + loss)).max(0.0).sqrt()
    }
}

#[derive(Clone, Debug)]
pub struct Tank {
    pub area: f64,
    pub height: f64,
    pub level: f64,
    /// Chlorine, grams.
    pub chlorine: f64,
    /// Water lost over the edge, cubic metres.
    pub spilled: f64,
    /// Chlorine lost with it, grams.
    pub spilled_chlorine: f64,
}

impl Tank {
    fn new(area: f64, height: f64, level: f64) -> Tank {
        Tank { area, height, level, chlorine: 0.0, spilled: 0.0, spilled_chlorine: 0.0 }
    }
    pub fn volume(&self) -> f64 {
        self.area * self.level
    }
    pub fn concentration(&self) -> f64 {
        if self.volume() > 1e-9 {
            self.chlorine / self.volume()
        } else {
            0.0
        }
    }
    /// Take out up to `v` cubic metres. Returns (water, chlorine).
    fn draw(&mut self, v: f64) -> (f64, f64) {
        let v = v.min(self.volume());
        let c = self.concentration() * v;
        self.level -= v / self.area;
        self.chlorine -= c;
        (v, c)
    }
    fn add(&mut self, v: f64, chlorine: f64) {
        self.level += v / self.area;
        self.chlorine += chlorine;
        if self.level > self.height {
            let over = (self.level - self.height) * self.area;
            let c = self.concentration() * over;
            self.level = self.height;
            self.chlorine -= c;
            self.spilled += over;
            self.spilled_chlorine += c;
        }
    }
}

/// How a sensor lies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    None,
    /// Keeps showing what it showed when the fault began.
    Stuck,
    /// Adds this much, in the sensor's unit.
    Offset(f64),
    /// Drifts by this much per second.
    Drift(f64),
    /// The wire is broken: no current.
    Open,
    /// Short circuit: more than full scale.
    Short,
}

/// A 4-20 mA transmitter: range, lag, noise.
#[derive(Clone, Debug)]
pub struct Sensor {
    pub name: &'static str,
    /// Value at 20 mA; 4 mA is zero.
    pub full: f64,
    lag: f64,
    /// Standard deviation as a share of full scale.
    noise: f64,
    state: f64,
    fault: Fault,
    held: f64,
    since: f64,
    reading: f64,
}

impl Sensor {
    fn new(name: &'static str, full: f64, lag: f64, noise: f64) -> Sensor {
        Sensor { name, full, lag, noise, state: 0.0, fault: Fault::None, held: 0.0, since: 0.0, reading: 0.0 }
    }

    pub fn fail(&mut self, f: Fault) {
        self.fault = f;
        self.held = self.reading;
        self.since = 0.0;
    }

    fn step(&mut self, truth: f64, dt: f64, r: &mut Rng) {
        self.state += (truth - self.state) * (dt / self.lag).min(1.0);
        self.since += dt;
        // Twelve uniform numbers make a passable normal one.
        let n: f64 = (0..12).map(|_| r.below(1 << 20) as f64 / (1u64 << 20) as f64).sum::<f64>() - 6.0;
        let honest = self.state + n * self.noise * self.full;
        self.reading = match self.fault {
            Fault::None | Fault::Open | Fault::Short => honest,
            Fault::Stuck => self.held,
            Fault::Offset(d) => honest + d,
            Fault::Drift(d) => honest + d * self.since,
        };
    }

    /// Loop current in microamperes, as the controller's input sees it. A
    /// transmitter saturates a little outside its range.
    pub fn microamps(&self) -> i32 {
        match self.fault {
            Fault::Open => 0,
            Fault::Short => 23_000,
            _ => (4000.0 + 16000.0 * self.reading / self.full).clamp(3800.0, 20500.0) as i32,
        }
    }
}

/// What the controller commands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Commands {
    pub v101_open: bool,
    pub p101_run: bool,
    pub p201_run: bool,
    /// Dosing rate, thousandths of the maximum.
    pub p201_rate: i32,
    pub p301_run: bool,
}

/// The sensors, in the order of the controller's input words 1 to 7.
pub const LT101: usize = 0;
pub const LT201: usize = 1;
pub const FT100: usize = 2;
pub const FT101: usize = 3;
pub const FT301: usize = 4;
pub const AT201: usize = 5;
pub const PT301: usize = 6;

#[derive(Clone)]
pub struct Plant {
    pub time: f64,
    pub raw: Tank,
    pub clear: Tank,
    /// Position of V-101, 0 closed to 1 open.
    pub v101: f64,
    pub sensors: [Sensor; 7],
    /// How far the town opens its taps, 0 to 1.
    pub demand: f64,
    /// Seconds a pump ran without water.
    pub dry: f64,
    /// Flows during the last step, cubic metres per second.
    pub q_in: f64,
    pub q_transfer: f64,
    pub q_town: f64,
    pub pressure: f64,
    // Balances since the start.
    taken: f64,
    delivered: f64,
    dosed: f64,
    delivered_chlorine: f64,
    decayed: f64,
    start_water: f64,
    rng: Rng,
}

/// Seconds for V-101 to travel from closed to open.
pub const VALVE_TRAVEL: f64 = 8.0;
const RIVER_HEAD: f64 = 2.0;
/// Valve and pipe: q = CV * opening * sqrt(2 g h).
const INLET: f64 = 1.2e-3;
pub const TRANSFER: Curve = Curve { h0: 9.0, k: 1.0e5 };
const TRANSFER_LIFT: f64 = 4.0;
const TRANSFER_LOSS: f64 = 5.0e4;
pub const TOWN: Curve = Curve { h0: 30.0, k: 4.0e5 };
/// Chlorine pump at full rate, grams per second.
pub const DOSE_MAX: f64 = 0.01;
/// First-order decay, per second: about half in a day.
const DECAY: f64 = 8.0e-6;

impl Plant {
    pub fn new(seed: u64) -> Plant {
        let mut p = Plant {
            time: 0.0,
            raw: Tank::new(2.0, 3.0, 1.0),
            clear: Tank::new(3.0, 3.0, 1.5),
            v101: 0.0,
            sensors: [
                Sensor::new("LT-101", 3.0, 0.5, 0.0007),
                Sensor::new("LT-201", 3.0, 0.5, 0.0007),
                Sensor::new("FT-100", 0.010, 1.0, 0.002),
                Sensor::new("FT-101", 0.010, 1.0, 0.002),
                Sensor::new("FT-301", 0.010, 1.0, 0.002),
                Sensor::new("AT-201", 2.0, 10.0, 0.003),
                Sensor::new("PT-301", 40.0, 0.3, 0.002),
            ],
            demand: 0.4,
            dry: 0.0,
            q_in: 0.0,
            q_transfer: 0.0,
            q_town: 0.0,
            pressure: 0.0,
            taken: 0.0,
            delivered: 0.0,
            dosed: 0.0,
            delivered_chlorine: 0.0,
            decayed: 0.0,
            start_water: 0.0,
            rng: Rng::new(seed),
        };
        p.clear.chlorine = 0.5 * p.clear.volume();
        p.dosed = p.clear.chlorine;
        p.start_water = p.raw.volume() + p.clear.volume();
        // The transmitters have been on for a while.
        for _ in 0..1000 {
            p.sense(0.1);
        }
        p
    }

    fn truth(&self) -> [f64; 7] {
        [self.raw.level, self.clear.level, self.q_in, self.q_transfer, self.q_town, self.clear.concentration(), self.pressure]
    }

    fn sense(&mut self, dt: f64) {
        let truth = self.truth();
        for (s, t) in self.sensors.iter_mut().zip(truth) {
            s.step(t, dt, &mut self.rng);
        }
    }

    /// Advance by `dt` seconds. Keep it at 0.1 or below.
    pub fn step(&mut self, c: &Commands, dt: f64) {
        self.time += dt;
        let travel = dt / VALVE_TRAVEL;
        self.v101 = if c.v101_open { (self.v101 + travel).min(1.0) } else { (self.v101 - travel).max(0.0) };

        // River to raw tank: the inlet is at the top, so the head is constant.
        self.q_in = INLET * self.v101 * (2.0 * G * RIVER_HEAD).sqrt();
        self.taken += self.q_in * dt;
        self.raw.add(self.q_in * dt, 0.0);

        // Raw tank to clear well, with chlorine on the way.
        let lift = TRANSFER_LIFT - self.raw.level;
        let want = if c.p101_run { TRANSFER.flow(lift, TRANSFER_LOSS) * dt } else { 0.0 };
        let (moved, carried) = self.raw.draw(want);
        self.q_transfer = moved / dt;
        let dry_transfer = c.p101_run && moved < 0.5 * want;
        let dose = if c.p201_run { DOSE_MAX * (c.p201_rate.clamp(0, 1000) as f64 / 1000.0) * dt } else { 0.0 };
        self.dosed += dose;
        self.clear.add(moved, carried + dose);

        // Clear well to town. The taps are a loss that grows as they close.
        let taps = 1.0e6 / self.demand.max(0.02).powi(2);
        let want = if c.p301_run { TOWN.flow(0.0, taps) * dt } else { 0.0 };
        let (out, chlorine) = self.clear.draw(want);
        self.q_town = out / dt;
        self.pressure = if out > 0.0 { taps * self.q_town * self.q_town } else { 0.0 };
        self.delivered += out;
        self.delivered_chlorine += chlorine;
        let dry_town = c.p301_run && out < 0.5 * want;
        if dry_transfer || dry_town {
            self.dry += dt;
        }

        for t in [&mut self.raw, &mut self.clear] {
            let lost = t.chlorine * (1.0 - (-DECAY * dt).exp());
            t.chlorine -= lost;
            self.decayed += lost;
        }
        self.sense(dt);
    }

    /// Water that the books cannot explain, cubic metres.
    pub fn water_error(&self) -> f64 {
        self.start_water + self.taken - self.delivered - self.raw.spilled - self.clear.spilled - self.raw.volume() - self.clear.volume()
    }

    /// Chlorine that the books cannot explain, grams.
    pub fn chlorine_error(&self) -> f64 {
        self.dosed
            - self.delivered_chlorine
            - self.decayed
            - self.raw.spilled_chlorine
            - self.clear.spilled_chlorine
            - self.raw.chlorine
            - self.clear.chlorine
    }

    pub fn delivered(&self) -> f64 {
        self.delivered
    }
}
