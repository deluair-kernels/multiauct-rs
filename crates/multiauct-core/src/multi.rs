//! Finite-deviation implementation of step-bid revealed preference.
//! Each rival is an independent draw of an entire non-focal schedule.
//! Values are weakly decreasing and constant on observed quantity blocks.
//! No overbidding restriction is imposed, even on a marginal uniform-price bid.
use crate::clear::{clear, clear_book, Step};
use crate::Result;
use microlp::{
    ComparisonOp::Le,
    OptimizationDirection::{self, Maximize, Minimize},
    Problem,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Uniform,
    Discriminatory,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub supply: f64,
    /// Each pair is [price, additional quantity], highest price first.
    pub bids: Vec<Vec<[f64; 2]>>,
    pub focal: usize,
    pub format: Format,
    /// Zero integrates the empirical resampling distribution exactly (up to nine rivals).
    pub draws: usize,
    pub bootstrap: usize,
    pub seed: u64,
    pub cap: f64,
    /// Price and cumulative quantity displacement sizes.
    pub tick: f64,
    pub delta: f64,
}

#[derive(Serialize)]
pub struct Bound {
    pub interval: [f64; 2],
    pub lower_ci95: [f64; 2],
    pub upper_ci95: [f64; 2],
}

#[derive(Serialize)]
pub struct Counterfactual {
    pub revenue: f64,
    pub bidder_surplus: [f64; 2],
}

#[derive(Serialize)]
pub struct Output {
    pub clearing_price: f64,
    pub sold: f64,
    pub realized_quantities: Vec<f64>,
    pub expected_focal_fills: Vec<f64>,
    pub focal_deviations: usize,
    pub profiles_per_fit: usize,

    pub focal_bounds: Vec<Bound>,
    pub minimum_regret: Vec<f64>,
    pub gross_welfare: [f64; 2],
    pub uniform: Counterfactual,
    pub discriminatory: Counterfactual,
}

// SplitMix64. Bounded draws use rejection to avoid modulo bias.
pub(crate) struct Random(pub(crate) u64);
impl Random {
    pub(crate) fn index(&mut self, n: usize) -> usize {
        let n = n as u64;
        loop {
            self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
            z ^= z >> 31;
            if z >= n.wrapping_neg() % n {
                return (z % n) as usize;
            }
        }
    }
}

fn deviations(i: &Input, own: &[Step]) -> Vec<Vec<Step>> {
    let mut schedules = vec![own.to_vec(), Vec::new()];
    let total = own.iter().map(|s| s.quantity).sum::<f64>();
    for (k, s) in own.iter().enumerate() {
        if k > 0 {
            schedules.push(own[..k].to_vec())
        }
        let next = own.get(k + 1);
        let low = next.map_or(0., |t| t.price);
        let high = if k > 0 {
            own[k - 1].price
        } else {
            f64::INFINITY
        };
        for p in [s.price - i.tick, s.price + i.tick, low, high] {
            if p.is_finite() && p > 0. && p >= low && p <= high && p != s.price {
                let mut alt = own.to_vec();
                alt[k].price = p;
                schedules.push(alt);
            }
        }
        // Move one endpoint, holding all the other cumulative endpoints fixed.
        let up = next.map_or((i.supply - total).max(0.), |t| t.quantity);
        for d in [-s.quantity.min(i.delta), up.min(i.delta)] {
            if d == 0. {
                continue;
            }
            let mut alt = own.to_vec();
            alt[k].quantity += d;
            if let Some(t) = alt.get_mut(k + 1) {
                t.quantity -= d;
            }
            alt.retain(|s| s.quantity > 0.);
            schedules.push(alt);
        }
    }
    schedules
}

// Fill observed value blocks from the left. An additional nuisance block
// beyond the last endpoint prices deviations expanding the final step.
fn fill(own: &[Step], mut quantity: f64, dest: &mut [f64]) {
    for (step, q) in own.iter().zip(dest.iter_mut()) {
        let take = quantity.min(step.quantity);
        *q += take;
        quantity -= take;
    }
    dest[own.len()] += quantity;
}

struct Moments {
    rows: Vec<Vec<f64>>,
    cap: f64,
    scale: f64,
}

impl Moments {
    // Row = (change in block fills / supply, change in payment / scale).
    // With u = v / cap, a deviation gains row.quantity * u - row.payment.
    fn optimize(
        &self,
        objective: &[f64],
        dir: OptimizationDirection,
        budget: Option<f64>,
    ) -> Result<f64> {
        let mut lp = Problem::new(dir);
        let vars: Vec<_> = objective.iter().map(|&c| lp.add_var(c, (0., 1.))).collect();
        for pair in vars.windows(2) {
            lp.add_constraint([(pair[1], 1.), (pair[0], -1.)], Le, 0.);
        }
        let regret = lp.add_var(
            if budget.is_none() { 1. } else { 0. },
            (0., budget.unwrap_or(f64::INFINITY)),
        );
        for row in &self.rows {
            let mut lhs: Vec<_> = vars.iter().copied().zip(row.iter().copied()).collect();
            lhs.push((regret, -1.));
            lp.add_constraint(lhs, Le, row[vars.len()]);
        }
        let sol = lp
            .solve()
            .map_err(|e| format!("valuation LP: {e}"))?
            .into_solution()
            .map_err(|_| "valuation LP interrupted")?;
        if !sol.objective().is_finite() || sol.status() != microlp::SolutionStatus::Optimal {
            return Err("invalid valuation optimum".into());
        }
        Ok(sol.objective())
    }
    fn extrema(&self, weights: &[f64], budget: f64) -> Result<[f64; 2]> {
        let lo = self.optimize(weights, Minimize, Some(budget))?;
        let hi = self.optimize(weights, Maximize, Some(budget))?;
        let max = weights.iter().sum::<f64>();
        if !lo.is_finite() || !hi.is_finite() || hi + 1e-7 < lo {
            return Err("unstable valuation interval".into());
        }
        Ok([
            lo.clamp(0., max) * self.cap,
            hi.max(lo).clamp(0., max) * self.cap,
        ])
    }
}

struct Fit {
    regret: f64,
    bounds: Vec<[f64; 2]>,
    welfare: [f64; 2],
    fills: Vec<f64>,
    deviations: usize,
    profiles: usize,
}

// Enumerate unordered samples of n rivals from n equiprobable schedules.
// Each count vector represents n! / product(c_i!) ordered bootstrap draws.
fn exact_counts(
    counts: &mut [usize],
    j: usize,
    left: usize,
    weight: f64,
    visit: &mut impl FnMut(&[usize], f64),
) {
    let mut mass = weight;
    for c in 0..=left {
        if c > 0 {
            mass /= c as f64
        }
        counts[j] = c;
        if j + 1 < counts.len() {
            exact_counts(counts, j + 1, left - c, mass, visit)
        } else if c == left {
            visit(counts, mass)
        }
    }
}

// The price grid, deviation menu and rival ranks do not change between
// bootstrap replicates. Keep the focal design immutable across workers.
struct Design<'a> {
    own: &'a [Step],
    prices: Vec<f64>,
    ranked: Vec<Vec<(usize, f64)>>,
    plans: Vec<Vec<f64>>,
}
impl<'a> Design<'a> {
    fn new(i: &Input, bids: &'a [Vec<Step>], focal: usize) -> Self {
        let own = &bids[focal];
        let schedules = deviations(i, own);
        let rivals: Vec<_> = bids
            .iter()
            .enumerate()
            .filter_map(|(n, b)| (n != focal).then_some(b))
            .collect();
        // Compress exact observed and deviation prices once. Resampled demand
        // is common to every candidate schedule in the same draw.
        let mut prices: Vec<_> = bids
            .iter()
            .chain(&schedules)
            .flatten()
            .map(|s| s.price)
            .collect();
        prices.sort_unstable_by(|a, b| b.total_cmp(a));
        prices.dedup();
        let index = |s: &Step| prices.binary_search_by(|p| s.price.total_cmp(p)).unwrap();
        let ranked: Vec<Vec<_>> = rivals
            .iter()
            .map(|schedule| schedule.iter().map(|s| (index(s), s.quantity)).collect())
            .collect();
        let mut plans: Vec<Vec<f64>> = Vec::new();
        for schedule in &schedules {
            let mut q = vec![0.; prices.len()];
            for step in schedule {
                q[index(step)] += step.quantity
            }
            if !plans.contains(&q) {
                plans.push(q)
            }
        }

        Self {
            own,
            prices,
            ranked,
            plans,
        }
    }
}

fn fit(i: &Input, design: &Design<'_>, won: f64, focal: usize, rep: usize) -> Result<Fit> {
    let Design {
        own,
        prices,
        ranked,
        plans,
    } = design;
    let mut rng = Random(
        i.seed
            .wrapping_add((rep as u64).wrapping_mul(0xd1b54a32d192ed03)),
    );
    let pool: Vec<_> = (0..ranked.len())
        .map(|j| &ranked[if rep == 0 { j } else { rng.index(ranked.len()) }])
        .collect();
    let mut demand = vec![0.; prices.len()];
    let n = own.len() + 1;
    let scale = i.supply * i.cap;
    let mut rows = vec![vec![0.; n + 1]; plans.len() - 1];
    let mut fills = vec![0.; n];
    let mut base = vec![0.; n];
    let mut alt = vec![0.; n];
    let mut profiles = 0;
    let mut accumulate = |demand: &[f64], weight: f64| {
        profiles += 1;
        let outcome = |plan: &[f64]| {
            let o = clear_book(prices, demand, plan, i.supply);
            let cost = match i.format {
                Format::Uniform => o.price * o.quantity,
                Format::Discriminatory => o.payment,
            };
            (o.quantity, cost)
        };
        let (won, cost) = outcome(&plans[0]);
        base.fill(0.);
        fill(own, won, &mut base);
        for (v, b) in fills.iter_mut().zip(&base) {
            *v += b * weight
        }
        for (plan, row) in plans[1..].iter().zip(&mut rows) {
            let (q, p) = outcome(plan);
            alt.fill(0.);
            fill(own, q, &mut alt);
            // Pair differences before accumulation to avoid subtracting large totals.
            for k in 0..n {
                row[k] += weight * ((alt[k] - base[k]) / i.supply)
            }
            row[n] += weight * ((p - cost) / scale);
        }
    };
    let r = ranked.len();
    if i.draws == 0 {
        let mass = (1..=r).fold(1., |p, k| p * k as f64 / r as f64);
        exact_counts(&mut vec![0; r], 0, r, mass, &mut |counts, weight| {
            demand.fill(0.);
            for (&c, &b) in counts.iter().zip(&pool) {
                for &(p, q) in b {
                    demand[p] += q * c as f64
                }
            }
            accumulate(&demand, weight);
        });
    } else {
        for _ in 0..i.draws {
            demand.fill(0.);
            for _ in 0..r {
                for &(p, q) in pool[rng.index(r)] {
                    demand[p] += q
                }
            }
            accumulate(&demand, 1. / i.draws as f64);
        }
    }
    if rows.iter().flatten().any(|v| !v.is_finite()) {
        return Err("non-finite expected deviation".into());
    }
    fills.pop();
    let deviations = rows.len();
    let moments = Moments {
        rows,
        cap: i.cap,
        scale,
    };
    let mut weights = vec![0.; n];
    let regret = moments.optimize(&weights, Minimize, None)?.max(0.);
    let budget = regret + 1e-8;
    let mut bounds = Vec::new();
    if focal == i.focal {
        for k in 0..own.len() {
            weights[k] = 1.;
            bounds.push(moments.extrema(&weights, budget)?);
            weights[k] = 0.;
        }
    }
    let mut welfare = [0.; 2];
    if rep == 0 && won > 0. {
        fill(own, won, &mut weights);
        for w in &mut weights {
            *w /= i.supply;
        }
        welfare = moments.extrema(&weights, budget)?.map(|v| v * i.supply);
    }
    Ok(Fit {
        fills,
        deviations,
        profiles,
        regret: regret * moments.scale,
        bounds,
        welfare,
    })
}

fn ci(mut samples: Vec<f64>) -> [f64; 2] {
    samples.sort_unstable_by(f64::total_cmp);
    [0.025, 0.975].map(|p| {
        let r = p * (samples.len() - 1) as f64;
        let low = samples[r.floor() as usize];
        low + (samples[r.ceil() as usize] - low) * r.fract()
    })
}

/// Estimate finite-deviation bounds and reprice the observed allocation.
/// A positive minimum regret means the empirical moment inequalities cannot
/// all hold exactly. Intervals then describe minimum-regret rationalizations.
pub fn solve(i: Input) -> Result<Output> {
    if i.bids.len() < 2
        || i.focal >= i.bids.len()
        || (i.draws == 0 && i.bids.len() > 10)
        || i.bootstrap < 2
    {
        return Err("need two or more schedules, valid focal index, positive draws or <=9 rivals for exact integration, and at least two bootstrap replicates".into());
    }
    if ![
        i.supply,
        i.cap,
        i.tick,
        i.delta,
        i.cap * i.supply,
        i.supply * i.bids.len() as f64,
    ]
    .iter()
    .all(|x| x.is_finite() && *x > 0.)
    {
        return Err(
            "supply, cap, tick, delta and supply times cap must be positive and finite".into(),
        );
    }
    let mut bids = Vec::new();
    for b in &i.bids {
        let mut prev = f64::INFINITY;
        let mut sum = 0.;
        let mut steps = Vec::new();
        for &[price, quantity] in b {
            if !(price > 0.
                && price < prev
                && quantity > 0.
                && quantity.is_finite()
                && (price + i.tick).is_finite()
                && price + i.tick > price
                && ((price + i.tick) * i.supply).is_finite())
            {
                return Err("need strictly decreasing positive prices and positive finite quantity increments".into());
            }
            prev = price;
            sum += quantity;
            steps.push(Step {
                price,
                quantity,
                focal: false,
            });
        }
        if b.is_empty() || sum > i.supply * (1. + 1e-12) {
            return Err("each bidder must request positive total quantity at most supply".into());
        }
        bids.push(steps);
    }
    let mut gross_welfare = [0.; 2];
    let mut minimum_regret = Vec::new();
    let mut point = Vec::new();
    // One weighted selection suffices for the whole observed allocation.
    let mut stack: Vec<_> = bids.iter().flatten().copied().collect();
    let out = clear(&mut stack, i.supply);
    let (mut higher, mut tied) = (0., 0.);
    for step in &stack {
        if step.price > out.price {
            higher += step.quantity
        } else if step.price == out.price {
            tied += step.quantity
        }
    }
    let fraction = if tied > 0. {
        ((i.supply - higher) / tied).clamp(0., 1.)
    } else {
        0.
    };
    let realized_quantities: Vec<f64> = bids
        .iter()
        .map(|b| {
            b.iter()
                .map(|step| {
                    if step.price > out.price {
                        step.quantity
                    } else if step.price == out.price {
                        step.quantity * fraction
                    } else {
                        0.
                    }
                })
                .sum()
        })
        .collect();
    let focal_design = Design::new(&i, &bids, i.focal);
    let mut expected_focal_fills = Vec::new();
    let (mut focal_deviations, mut profiles_per_fit) = (0, 0);
    for (idx, &won) in realized_quantities.iter().enumerate() {
        let other;
        let design = if idx == i.focal {
            &focal_design
        } else {
            other = Design::new(&i, &bids, idx);
            &other
        };
        let fit = fit(&i, design, won, idx, 0)?;
        minimum_regret.push(fit.regret);
        for (w, v) in gross_welfare.iter_mut().zip(fit.welfare) {
            *w += v;
        }
        if idx == i.focal {
            point = fit.bounds;
            focal_deviations = fit.deviations;
            profiles_per_fit = fit.profiles;
            expected_focal_fills = fit.fills;
        }
    }
    // Replicate-indexed random streams keep results independent of thread count.
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(i.bootstrap);
    let mut boot = vec![Vec::new(); i.bootstrap];
    std::thread::scope(|scope| -> Result<()> {
        let chunk = i.bootstrap.div_ceil(workers);
        let mut handles = Vec::new();
        for (k, part) in boot.chunks_mut(chunk).enumerate() {
            let (i, design) = (&i, &focal_design);
            handles.push(scope.spawn(move || -> Result<()> {
                for (j, slot) in part.iter_mut().enumerate() {
                    *slot = fit(i, design, 0., i.focal, k * chunk + j + 1)?.bounds;
                }
                Ok(())
            }));
        }
        for h in handles {
            h.join().map_err(|_| "bootstrap worker failed")??;
        }
        Ok(())
    })?;
    let focal_bounds = point
        .into_iter()
        .enumerate()
        .map(|(k, interval)| Bound {
            interval,
            lower_ci95: ci(boot.iter().map(|v| v[k][0]).collect()),
            upper_ci95: ci(boot.iter().map(|v| v[k][1]).collect()),
        })
        .collect();

    let reprice = |revenue| Counterfactual {
        revenue,
        bidder_surplus: gross_welfare.map(|v| v - revenue),
    };
    Ok(Output {
        clearing_price: out.price,
        sold: out.sold,
        realized_quantities,
        expected_focal_fills,
        focal_deviations,
        profiles_per_fit,
        focal_bounds,
        minimum_regret,
        gross_welfare,
        uniform: reprice(out.price * out.sold),
        discriminatory: reprice(out.revenue),
    })
}
