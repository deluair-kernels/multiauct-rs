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
    pub focal_bounds: Vec<Bound>,
    pub minimum_regret: Vec<f64>,
    pub gross_welfare: [f64; 2],
    pub uniform: Counterfactual,
    pub discriminatory: Counterfactual,
}

// SplitMix64. Bounded draws use rejection to avoid modulo bias.
struct Random(u64);
impl Random {
    fn index(&mut self, n: usize) -> usize {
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
}

fn fit(i: &Input, bids: &[Vec<Step>], focal: usize, rep: usize) -> Result<Fit> {
    let mut rng = Random(
        i.seed
            .wrapping_add((rep as u64).wrapping_mul(0xd1b54a32d192ed03)),
    );
    let own = &bids[focal];
    let schedules = deviations(i, own);
    let rivals: Vec<_> = bids
        .iter()
        .enumerate()
        .filter_map(|(n, b)| (n != focal).then_some(b))
        .collect();
    let pool: Vec<_> = if rep == 0 {
        rivals
    } else {
        (0..rivals.len())
            .map(|_| rivals[rng.index(rivals.len())])
            .collect()
    };
    let max_len = bids.iter().map(Vec::len).sum();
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
    let ranked: Vec<Vec<_>> = pool
        .iter()
        .map(|schedule| schedule.iter().map(|s| (index(s), s.quantity)).collect())
        .collect();
    let plans: Vec<_> = schedules
        .iter()
        .map(|schedule| {
            let mut q = vec![0.; prices.len()];
            for s in schedule {
                q[index(s)] += s.quantity;
            }
            q
        })
        .collect();
    let mut demand = vec![0.; prices.len()];
    let mut stack = Vec::with_capacity(max_len);
    let n = own.len() + 1;
    let scale = i.supply * i.cap;
    let mut rows = vec![vec![0.; n + 1]; schedules.len()];
    for _ in 0..i.draws {
        demand.fill(0.);
        for _ in 0..ranked.len() {
            for &(p, q) in &ranked[rng.index(ranked.len())] {
                demand[p] += q;
            }
        }
        for (plan, row) in plans.iter().zip(&mut rows) {
            let out = clear_book(&prices, &demand, plan, i.supply);
            fill(own, out.quantity, row);
            row[n] += match i.format {
                Format::Uniform => out.price * out.quantity,
                Format::Discriminatory => out.payment,
            };
        }
    }
    let base = rows.remove(0);
    for row in &mut rows {
        for k in 0..=n {
            row[k] = (row[k] - base[k]) / (i.draws as f64) / if k == n { scale } else { i.supply };
            if !row[k].is_finite() {
                return Err("non-finite expected deviation".into());
            }
        }
    }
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
    if rep == 0 {
        stack.clear();
        for (idx, b) in bids.iter().enumerate() {
            stack.extend(b.iter().copied().map(|mut s| {
                s.focal = idx == focal;
                s
            }));
        }
        let won = clear(&mut stack, i.supply).quantity;
        if won > 0. {
            fill(own, won, &mut weights);
            for w in &mut weights {
                *w /= i.supply;
            }
            welfare = moments.extrema(&weights, budget)?.map(|v| v * i.supply);
        }
    }
    Ok(Fit {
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
    if i.bids.len() < 2 || i.focal >= i.bids.len() || i.draws == 0 || i.bootstrap < 2 {
        return Err("need two or more schedules, valid focal index, positive draws, and at least two bootstrap replicates".into());
    }
    if ![i.supply, i.cap, i.tick, i.delta, i.cap * i.supply]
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
    for idx in 0..bids.len() {
        let fit = fit(&i, &bids, idx, 0)?;
        minimum_regret.push(fit.regret);
        for (w, v) in gross_welfare.iter_mut().zip(fit.welfare) {
            *w += v;
        }
        if idx == i.focal {
            point = fit.bounds;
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
            let (i, bids) = (&i, &bids);
            handles.push(scope.spawn(move || -> Result<()> {
                for (j, slot) in part.iter_mut().enumerate() {
                    *slot = fit(i, bids, i.focal, k * chunk + j + 1)?.bounds;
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
    let mut stack = bids.into_iter().flatten().collect::<Vec<_>>();
    let out = clear(&mut stack, i.supply);
    let reprice = |revenue| Counterfactual {
        revenue,
        bidder_surplus: gross_welfare.map(|v| v - revenue),
    };
    Ok(Output {
        focal_bounds,
        minimum_regret,
        gross_welfare,
        uniform: reprice(out.price * out.sold),
        discriminatory: reprice(out.revenue),
    })
}
