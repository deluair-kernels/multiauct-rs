//! First-price IPV equilibrium on [0,1] with power CDFs.
//! For procurement the modeled value is one minus cost.
use crate::Result;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    /// Independent F_i(v) = v^a_i, using v = 1 - cost for procurement.
    pub powers: Vec<f64>,
    /// Sale reserve or procurement price ceiling.
    pub reserve: f64,
    #[serde(default)]
    pub procurement: bool,
    #[serde(default)]
    /// Zero-based procurement bidders sharing their costs and submitting one bid.
    pub ring: Vec<usize>,
    #[serde(default)]
    /// Replace the supplied reserve with a numerical optimum in each scenario.
    pub optimize: bool,
    #[serde(default = "mesh")]
    pub steps: usize,
}

fn mesh() -> usize {
    512
}

#[derive(Serialize)]
pub struct Output {
    pub competitive: Outcome,
    pub ring: Option<Outcome>,
}

#[derive(Serialize)]
pub struct Outcome {
    pub reserve: f64,
    pub trade_probability: f64,
    /// Unconditional transfer (zero when there is no trade).
    pub expected_payment: f64,
    /// Sale revenue or expected savings relative to a unit outside cost.
    pub objective: f64,
    /// Largest gain from any alternative bid on this mesh, across all types.
    pub max_grid_regret: f64,
    pub curve: Vec<Point>,
}

#[derive(Serialize)]
pub struct Point {
    pub bid: f64,
    /// Values or costs in input order, with any merged ring moved to the end.
    pub types: Vec<f64>,
}

// Expected profit is affine in type with increasing slope P(win | bid).
// Best response indices are monotone, so a midpoint optimum bounds both halves.
fn regret(
    types: &[f64],
    bids: &[f64],
    wins: &[f64],
    rows: std::ops::Range<usize>,
    lo: usize,
    hi: usize,
) -> f64 {
    if rows.is_empty() {
        return 0.;
    }
    let mid = rows.start + rows.len() / 2;
    let gain = |j: usize| (types[mid] - bids[j]) * wins[j];
    let mut best = lo;
    for j in lo + 1..=hi {
        if gain(j) > gain(best) {
            best = j
        }
    }
    (gain(best) - gain(mid))
        .max(0.)
        .max(regret(types, bids, wins, rows.start..mid, lo, best))
        .max(regret(types, bids, wins, mid + 1..rows.end, best, hi))
}

// At z=(product F_i)^(1/A), represent inverse values as z exp(l_i).
// The midpoint residual for bidder i is (v_i-b) Δlog F_{-i} - Δb.
// Its linearization gives δl_left = u + v δl_right + p δb_left + q δb_right.
#[derive(Clone, Copy, Default)]
struct Row {
    u: f64,
    v: f64,
    p: f64,
    q: f64,
    k: f64,
}

struct Grid<'a> {
    a: &'a [f64],
    total: f64,
    b: Vec<f64>,
    l: Vec<f64>,
    rows: Vec<Row>,
    c: Vec<f64>,
    dl: Vec<f64>,
}

impl<'a> Grid<'a> {
    fn new(a: &'a [f64], steps: usize) -> Self {
        Self {
            a,
            total: a.iter().sum(),
            b: vec![0.; steps + 1],
            l: vec![0.; (steps + 1) * a.len()],
            rows: vec![Row::default(); steps * a.len()],
            c: vec![0.; steps + 1],
            dl: vec![0.; a.len()],
        }
    }

    fn equilibrium(&mut self, r: f64) -> Result<f64> {
        let n = self.a.len();
        let steps = self.b.len() - 1;
        let h = (1. - r) / steps as f64;
        let max = self.a.iter().copied().fold(0., f64::max);
        let power = self.total * (1. - 1. / n as f64);
        self.l.fill(0.);
        self.b[0] = r;
        for (j, bid) in self.b.iter_mut().enumerate().skip(1) {
            let z = r + j as f64 * h;
            *bid = (power * z + r * (r / z).powf(power)) / (1. + power);
        }
        for _ in 0..40 {
            let mut error: f64 = 0.;
            // Carry δb_j = c_j + k_j · δl_j forward. The weighted identity
            // sum a_i l_i = 0 closes the two scalar bid equations at each cell.
            for j in 0..steps {
                let m = r + (j as f64 + 0.5) * h;
                // Damp midpoint oscillations near the singular reserve for a dominant bidder.
                let w = if max > 2. * (self.total - max) && r > 0. && j > 0 && j < 4 {
                    0.1
                } else {
                    0.5
                };
                let mid = (1. - w) * self.b[j] + w * self.b[j + 1];
                let mut c = self.c[j];
                let (mut kp, mut kq, mut u, mut p, mut q) = (0., 0., 0., 0., 0.);
                for (i, &a) in self.a.iter().enumerate() {
                    let idx = j * n + i;
                    let k = if j == 0 { 0. } else { self.rows[idx - n].k };
                    let row = &mut self.rows[idx];
                    let (left, right) = (self.l[idx], self.l[idx + n]);
                    let vl = (m - 0.5 * h) * left.exp();
                    let vr = (m + 0.5 * h) * right.exp();
                    let val = (1. - w) * vl + w * vr;
                    let gap = val - mid;
                    let g = (self.total - a) * h / m - a * (right - left);
                    let d = (1. - w) * vl * g + a * gap;
                    row.u = (self.b[j + 1] - self.b[j] - gap * g) / d;
                    row.v = (a * gap - w * vr * g) / d;
                    row.p = ((1. - w) * g - 1.) / d;
                    row.q = (w * g + 1.) / d;
                    row.k = k * row.v;
                    c += k * row.u;
                    kp += k * row.p;
                    kq += k * row.q;
                    u += a * row.u;
                    p += a * row.p;
                    q += a * row.q;
                }
                let det = q * (1. - kp) + p * kq;
                if !det.is_finite() || det == 0. {
                    return Err("singular Newton system, check powers or mesh".into());
                }
                self.c[j + 1] = (-u * (1. - kp) - p * c) / det;
                for (row, &a) in self.rows[j * n..(j + 1) * n].iter_mut().zip(self.a) {
                    row.k = (-a * row.v * (1. - kp) - p * row.k) / det;
                }
            }
            // At the common top bid all inverse types are one.
            self.dl.fill(0.);
            let mut db = self.c[steps];
            self.b[steps] += db;
            for j in (0..steps).rev() {
                let mut prev = self.c[j];
                let mut scale = 1.;
                for (i, &dl) in self.dl.iter().enumerate() {
                    let idx = j * n + i;
                    let row = self.rows[idx];
                    if j > 0 {
                        let k = self.rows[idx - n].k;
                        prev += k * (row.u + row.v * dl + row.q * db);
                        scale -= k * row.p;
                    }
                }
                prev /= scale;
                self.b[j] += prev;
                error = error.max(db.abs());
                for (i, dl) in self.dl.iter_mut().enumerate() {
                    let idx = j * n + i;
                    let row = self.rows[idx];
                    *dl = row.u + row.v * *dl + row.p * prev + row.q * db;
                    self.l[idx] += *dl;
                    error = error.max(dl.abs());
                }
                db = prev;
            }
            if error < 1e-11 {
                // Integrate the piecewise-linear bid against d(z^A) exactly.
                let mut payment = self.b[steps] - r.powf(self.total + 1.);
                let mut last = r.powf(self.total + 1.);
                for j in 1..=steps {
                    let z = r + j as f64 * h;
                    let next = z.powf(self.total + 1.);
                    payment -=
                        (self.b[j] - self.b[j - 1]) * (next - last) / (h * (self.total + 1.));
                    last = next;
                    if self.b[j] <= self.b[j - 1] || !self.b[j].is_finite() {
                        return Err(
                            "unresolved bid spacing, change grid size or check powers".into()
                        );
                    }
                    for i in 0..n {
                        let v = z * self.l[j * n + i].exp();
                        let prev = if j == 1 {
                            r
                        } else {
                            (z - h) * self.l[(j - 1) * n + i].exp()
                        };
                        if !v.is_finite() || v <= prev || v <= self.b[j] {
                            return Err(
                                "invalid inverse strategy, change grid size or check powers".into(),
                            );
                        }
                    }
                }
                if (r * (1. - r.powf(self.total))..=1. - r.powf(self.total)).contains(&payment) {
                    return Ok(payment);
                }
            }
        }
        Err("equilibrium did not converge, refine the grid or check powers".into())
    }

    fn optimum(&mut self) -> Result<f64> {
        // Bracket the best sampled revenue, then maximize locally by golden section.
        let mut best = (0., self.equilibrium(0.)?);
        for i in 1..16 {
            let r = i as f64 / 16.;
            let revenue = self.equilibrium(r)?;
            if revenue > best.1 {
                best = (r, revenue);
            }
        }
        let (mut lo, mut hi) = ((best.0 - 0.0625).max(0.), best.0 + 0.0625);
        let f = (5f64.sqrt() - 1.) / 2.;
        let (mut x, mut y) = (hi - f * (hi - lo), lo + f * (hi - lo));
        let (mut fx, mut fy) = (self.equilibrium(x)?, self.equilibrium(y)?);
        while hi - lo > 1e-7 {
            if fx < fy {
                lo = x;
                x = y;
                fx = fy;
                y = lo + f * (hi - lo);
                fy = self.equilibrium(y)?;
            } else {
                hi = y;
                y = x;
                fy = fx;
                x = hi - f * (hi - lo);
                fx = self.equilibrium(x)?;
            }
        }
        Ok(if best.1 >= fx.max(fy) {
            best.0
        } else if fx >= fy {
            x
        } else {
            y
        })
    }

    fn grid_regret(&self, r: f64) -> f64 {
        let steps = self.b.len() - 1;
        let mut types = vec![r; steps + 1];
        let mut wins = vec![0.; steps + 1];
        let mut largest: f64 = 0.;
        // Evaluate the rivals' log CDF sum directly from the returned strategies.
        let logs: Vec<_> = (0..=steps)
            .map(|j| {
                let z = r + (1. - r) * j as f64 / steps as f64;
                self.a
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        a * (z.ln()
                            + if j == 0 {
                                0.
                            } else {
                                self.l[j * self.a.len() + i]
                            })
                    })
                    .sum::<f64>()
            })
            .collect();
        for (i, a) in self.a.iter().enumerate() {
            for j in 0..=steps {
                let z = r + (1. - r) * j as f64 / steps as f64;
                if j != 0 {
                    types[j] = z * self.l[j * self.a.len() + i].exp()
                }
                wins[j] = if z == 0. {
                    0.
                } else {
                    (logs[j] - a * types[j].ln()).exp()
                };
            }
            largest = largest.max(regret(&types, &self.b, &wins, 0..steps + 1, 0, steps));
        }
        largest
    }

    fn outcome(mut self, input: &Input) -> Result<Outcome> {
        let price = |x: f64| if input.procurement { 1. - x } else { x };
        let reserve = if input.optimize {
            self.optimum()?
        } else {
            price(input.reserve)
        };
        if reserve == 1. {
            return Ok(Outcome {
                reserve: price(reserve),
                trade_probability: 0.,
                expected_payment: 0.,
                objective: 0.,
                max_grid_regret: 0.,
                curve: vec![],
            });
        }
        let objective = self.equilibrium(reserve)?;
        let trade_probability = 1. - reserve.powf(self.total);
        let expected_payment = if input.procurement {
            trade_probability - objective
        } else {
            objective
        };
        let curve = self
            .b
            .iter()
            .enumerate()
            .map(|(j, &bid)| {
                let z = reserve + (1. - reserve) * j as f64 / input.steps as f64;
                let types = (0..self.a.len())
                    .map(|i| {
                        price(if j == 0 {
                            reserve
                        } else {
                            z * self.l[j * self.a.len() + i].exp()
                        })
                    })
                    .collect();
                Point {
                    bid: price(bid),
                    types,
                }
            })
            .collect();
        Ok(Outcome {
            reserve: price(reserve),
            trade_probability,
            expected_payment,
            max_grid_regret: self.grid_regret(reserve),
            objective,
            curve,
        })
    }
}

/// Solve the inverse-strategy boundary value problem using damped near-reserve
/// collocation and structured Newton elimination. Reject nonmonotone curves.
pub fn solve(input: Input) -> Result<Output> {
    let n = input.powers.len();
    if n < 2
        || input.powers.iter().any(|&a| !a.is_finite() || a <= 0.)
        || !input.powers.iter().sum::<f64>().is_finite()
        || !(0.0..=1.).contains(&input.reserve)
        || input.steps < 32
        || n.saturating_mul(input.steps) > 8_000_000
    {
        return Err(
            "need >=2 positive finite powers, reserve in [0,1], >=32 steps and <=8M bidder-steps"
                .into(),
        );
    }
    let ring = if input.ring.is_empty() {
        None
    } else {
        let mut members = vec![false; n];
        if !input.procurement || input.ring.len() < 2 || input.ring.len() >= n {
            return Err("a procurement ring needs at least two members and one outsider".into());
        }
        for &i in &input.ring {
            if i >= n || members[i] {
                return Err("invalid or duplicate ring member".into());
            }
            members[i] = true;
        }
        let mut powers = Vec::new();
        let mut merged = 0.;
        for (&a, member) in input.powers.iter().zip(members) {
            if member {
                merged += a;
            } else {
                powers.push(a);
            }
        }
        powers.push(merged);
        Some(Grid::new(&powers, input.steps).outcome(&input)?)
    };
    Ok(Output {
        competitive: Grid::new(&input.powers, input.steps).outcome(&input)?,
        ring,
    })
}
