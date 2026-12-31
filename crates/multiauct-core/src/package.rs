//! Binary package winner determination and Day–Cramton VCG-nearest pricing.
use crate::Result;
use clarabel::{algebra::CscMatrix, solver::*};
use microlp::{
    ComparisonOp::{Ge, Le},
    LinearExpr,
    OptimizationDirection::{Maximize, Minimize},
    Problem, Solution, SolutionStatus,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub supply: Vec<u32>,
    pub bidders: Vec<Bidder>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bidder {
    pub rule: Rule,
    pub bids: Vec<Bid>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Rule {
    Xor,
    Or,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bid {
    pub quantities: Vec<u32>,
    /// Total price of the package, in integer ticks.
    pub value: i64,
}

#[derive(Debug, Serialize)]
pub struct Allocation {
    /// Bid indices within each bidder's own list.
    pub allocation: Vec<Vec<usize>>,
    pub welfare: i64,
    pub values: Vec<i64>,
}

#[derive(Debug, Serialize)]
pub struct Output {
    pub allocation: Vec<Vec<usize>>,
    pub welfare: i64,
    pub vcg: Vec<i64>,
    pub core: Vec<f64>,
    pub cuts: usize,
    pub components: usize,
    pub core_revenue: f64,
    /// Positive part of the last separation residual, summed over components.
    pub blocking_gain: f64,
}

fn optimize(problem: Problem) -> Result<Solution> {
    let solution = problem
        .solve()
        .map_err(|e| e.to_string())?
        .into_solution()
        .map_err(|_| "interrupted optimization")?;
    if solution.status() != SolutionStatus::Optimal || !solution.objective().is_finite() {
        return Err("no finite optimal solution".into());
    }
    Ok(solution)
}

// Separation subtracts utility from the first accepted package of each bidder.
// For OR bids the extra binary variable charges that utility exactly once.
fn wdp(input: &Input, excluded: Option<usize>, utility: &[f64]) -> Result<Allocation> {
    let mut model = Problem::new(Maximize);
    let mut capacities = vec![LinearExpr::empty(); input.supply.len()];
    let mut variables = Vec::new();
    for (i, bidder) in input.bidders.iter().enumerate() {
        if Some(i) == excluded {
            continue;
        }
        let penalty = utility.get(i).copied().unwrap_or(0.);
        let mut active = None;
        let mut row = LinearExpr::empty();
        let mut count = 0;
        for (j, bid) in bidder.bids.iter().enumerate() {
            if bid.value == 0 || bid.quantities.iter().zip(&input.supply).any(|(q, s)| q > s) {
                continue;
            }
            let amount = bid.value as f64;
            let x = match bidder.rule {
                Rule::Xor => model.add_binary_var(amount - penalty),
                Rule::Or => model.add_binary_var(amount),
            };
            if matches!(bidder.rule, Rule::Or) && penalty > 0. {
                let y = *active.get_or_insert_with(|| model.add_binary_var(-penalty));
                model.add_constraint([(x, 1.), (y, -1.)], Le, 0.);
            }
            count += 1;
            row.add(x, 1.);
            variables.push((i, j, x));
            for (cap, &q) in capacities.iter_mut().zip(&bid.quantities) {
                if q != 0 {
                    cap.add(x, q as f64);
                }
            }
        }
        if let Some(y) = active {
            row.add(y, -1.);
            model.add_constraint(row, Ge, 0.);
        } else if count > 1 && matches!(bidder.rule, Rule::Xor) {
            model.add_constraint(row, Le, 1.);
        }
    }
    let n = input.bidders.len();
    let mut result = Allocation {
        allocation: vec![vec![]; n],
        welfare: 0,
        values: vec![0; n],
    };
    if variables.is_empty() {
        return Ok(result);
    }
    for (row, &s) in capacities.into_iter().zip(&input.supply) {
        model.add_constraint(row, Le, s as f64);
    }
    let sol = optimize(model)?;
    let mut remaining = input.supply.clone();
    for (i, j, x) in variables {
        if sol.var_value(x) > 0.5 {
            let bidder = &input.bidders[i];
            if matches!(bidder.rule, Rule::Xor) && !result.allocation[i].is_empty() {
                return Err("MILP violated bidder exclusivity".into());
            }
            let bid = &bidder.bids[j];
            for (s, q) in remaining.iter_mut().zip(&bid.quantities) {
                *s = s.checked_sub(*q).ok_or("MILP exceeded supply")?;
            }
            result.allocation[i].push(j);
            result.values[i] += bid.value;
            result.welfare += bid.value;
        }
    }
    let adjusted = result.welfare as f64
        - result
            .values
            .iter()
            .zip(utility)
            .filter(|(v, _)| **v != 0)
            .map(|(_, u)| *u)
            .sum::<f64>();
    if (sol.objective() - adjusted).abs() > 1e-5 + 1e-13 * result.welfare as f64 {
        return Err("MILP objective disagrees with integer allocation".into());
    }
    Ok(result)
}

/// Maximize declared welfare. Zero and individually infeasible packages are skipped.
pub fn allocate(input: &Input) -> Result<Allocation> {
    validate(input)?;
    wdp(input, None, &[])
}
fn validate(input: &Input) -> Result<()> {
    if input.supply.is_empty() {
        return Err("empty supply vector".into());
    }
    let mut total = 0_i128;
    for bid in input.bidders.iter().flat_map(|b| &b.bids) {
        if bid.value < 0
            || bid.quantities.len() != input.supply.len()
            || bid.quantities.iter().all(|&q| q == 0)
        {
            return Err(
                "expected a nonnegative price and a nonempty package matching supply dimensions"
                    .into(),
            );
        }
        total += bid.value as i128;
    }
    if total > 1 << 40 {
        return Err("aggregate bid value exceeds 2^40 ticks, rescale prices".into());
    }
    Ok(())
}

/// Clarke pivot payments from deletion of each winning bidder's complete bid list.
pub fn vcg(input: &Input) -> Result<(Allocation, Vec<i64>)> {
    let winners = allocate(input)?;
    let mut pivot = vec![0; input.bidders.len()];
    for (i, &value) in winners.values.iter().enumerate() {
        if value == 0 {
            continue;
        }
        pivot[i] = wdp(input, Some(i), &[])?.welfare - (winners.welfare - value);
        if !(0..=value).contains(&pivot[i]) {
            return Err("inconsistent winner deletion optimum".into());
        }
    }
    Ok((winners, pivot))
}

struct Cut {
    outside: Vec<usize>,
    premium: i64,
}

// Work in premiums above VCG. Fix their sum to the restricted LP optimum
// before projecting zero onto that face with a strictly convex QP.
fn project(caps: &[i64], cuts: &[Cut]) -> Result<Vec<f64>> {
    let n = caps.len();
    let mut lp = Problem::new(Minimize);
    let z: Vec<_> = caps
        .iter()
        .map(|&cap| lp.add_var(1., (0., cap as f64)))
        .collect();
    for cut in cuts {
        lp.add_constraint(
            cut.outside.iter().map(|&i| (z[i], 1.)),
            Ge,
            cut.premium as f64,
        );
    }
    let revenue = optimize(lp)?.objective();
    let scale = revenue.max(1.);
    let mut rhs = vec![revenue / scale];
    let mut rows = Vec::new();
    let mut cols = Vec::new();
    let mut vals = Vec::new();
    let mut entry = |r, c, v| {
        rows.push(r);
        cols.push(c);
        vals.push(v);
    };
    for (i, &cap) in caps.iter().enumerate() {
        entry(0, i, 1.);
        entry(rhs.len(), i, 1.);
        rhs.push((cap as f64 / scale).min(1.));
        entry(rhs.len(), i, -1.);
        rhs.push(0.);
    }
    for cut in cuts {
        for &i in &cut.outside {
            entry(rhs.len(), i, -1.);
        }
        rhs.push(-(cut.premium as f64) / scale);
    }
    let a = CscMatrix::new_from_triplets(rhs.len(), n, rows, cols, vals);
    let settings = DefaultSettings {
        verbose: false,
        tol_gap_abs: 1e-11,
        tol_gap_rel: 1e-11,
        tol_feas: 1e-11,
        ..Default::default()
    };
    let cones = [ZeroConeT(1), NonnegativeConeT(rhs.len() - 1)];
    let mut solver = DefaultSolver::new(
        &CscMatrix::identity(n),
        &vec![0.; n],
        &a,
        &rhs,
        &cones,
        settings,
    )
    .map_err(|e| e.to_string())?;
    solver.solve();
    if solver.solution.status != SolverStatus::Solved {
        return Err(format!("core projection: {:?}", solver.solution.status));
    }
    let premium: Vec<_> = solver
        .solution
        .x
        .iter()
        .zip(caps)
        .map(|(&x, &cap)| (x * scale).clamp(0., cap as f64))
        .collect();
    if premium.iter().any(|x| !x.is_finite())
        || (premium.iter().sum::<f64>() - revenue).abs() > 1e-7 + scale * 1e-9
    {
        return Err("core projection missed the minimum-revenue face".into());
    }
    Ok(premium)
}

// A bidder stays in one component even if its packages touch disjoint goods.
// Across components both welfare and pivot sums are additive. The full core
// restricts to each local core by including all other components in a coalition.
fn components(input: &Input) -> Vec<Vec<usize>> {
    let n = input.bidders.len();
    let mut links = vec![Vec::new(); n];
    let mut owner = vec![None::<usize>; input.supply.len()];
    for (i, bidder) in input.bidders.iter().enumerate() {
        for bid in &bidder.bids {
            if bid.value == 0 || bid.quantities.iter().zip(&input.supply).any(|(q, s)| q > s) {
                continue;
            }
            for (j, &q) in bid.quantities.iter().enumerate() {
                if q == 0 {
                    continue;
                }
                let k = *owner[j].get_or_insert(i);
                if i != k {
                    links[i].push(k);
                    links[k].push(i)
                }
            }
        }
    }
    let mut visited = vec![false; n];
    let mut groups = Vec::new();
    for i in 0..n {
        if visited[i] {
            continue;
        }
        visited[i] = true;
        let mut stack = vec![i];
        let mut group = Vec::new();
        while let Some(j) = stack.pop() {
            group.push(j);
            for &k in &links[j] {
                if !visited[k] {
                    visited[k] = true;
                    stack.push(k)
                }
            }
        }
        group.sort_unstable();
        groups.push(group);
    }
    groups
}

/// Factor independent markets before solving the deletion and separation MILPs.
pub fn solve(input: Input) -> Result<Output> {
    validate(&input)?;
    let groups = components(&input);
    if groups.len() == 1 {
        return price(&input);
    }
    let n = input.bidders.len();
    let mut out = Output {
        allocation: vec![vec![]; n],
        welfare: 0,
        vcg: vec![0; n],
        core: vec![0.; n],
        cuts: 0,
        components: groups.len(),
        core_revenue: 0.,
        blocking_gain: 0.,
    };
    for group in groups {
        let mut local = price(&Input {
            supply: input.supply.clone(),
            bidders: group.iter().map(|&i| input.bidders[i].clone()).collect(),
        })?;
        out.welfare += local.welfare;
        out.cuts += local.cuts;
        out.blocking_gain += local.blocking_gain;
        out.core_revenue += local.core_revenue;
        for (k, i) in group.into_iter().enumerate() {
            out.allocation[i] = std::mem::take(&mut local.allocation[k]);
            out.vcg[i] = local.vcg[k];
            out.core[i] = local.core[k];
        }
    }
    Ok(out)
}

fn price(input: &Input) -> Result<Output> {
    let (winners, vcg) = vcg(input)?;
    let mut blocking_gain = 0.;
    let free: Vec<_> = winners
        .values
        .iter()
        .enumerate()
        .filter_map(|(i, &v)| (v > vcg[i]).then_some(i))
        .collect();
    let caps: Vec<_> = free.iter().map(|&i| winners.values[i] - vcg[i]).collect();
    let mut core: Vec<_> = vcg.iter().map(|&x| x as f64).collect();
    let mut cuts: Vec<Cut> = Vec::new();
    while free.len() > 1 {
        let utility: Vec<_> = winners
            .values
            .iter()
            .zip(&core)
            .map(|(&v, p)| v as f64 - p)
            .collect();
        let block = wdp(input, None, &utility)?;
        let mut required = block.welfare;
        let mut paid = 0.;
        for (i, &v) in block.values.iter().enumerate() {
            if v > 0 {
                required -= winners.values[i];
            } else {
                required -= vcg[i];
                paid += core[i] - vcg[i] as f64;
            }
        }
        if required as f64 - paid <= 1e-7 + 1e-9 * paid + 1e-14 * winners.welfare as f64 {
            blocking_gain = (required as f64 - paid).max(0.);
            break;
        }
        let outside: Vec<_> = free
            .iter()
            .enumerate()
            .filter_map(|(k, &i)| (block.values[i] == 0).then_some(k))
            .collect();
        if outside.is_empty()
            || cuts
                .iter()
                .any(|c| c.outside == outside && c.premium >= required)
        {
            return Err("coalition separation failed numerical consistency check".into());
        }
        cuts.push(Cut {
            outside,
            premium: required,
        });
        for (&i, z) in free.iter().zip(project(&caps, &cuts)?) {
            core[i] = vcg[i] as f64 + z;
        }
    }
    Ok(Output {
        components: 1,
        core_revenue: core.iter().sum(),
        blocking_gain,
        allocation: winners.allocation,
        welfare: winners.welfare,
        vcg,
        core,
        cuts: cuts.len(),
    })
}
