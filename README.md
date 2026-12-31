# multiauct-rs

A Rust library and JSON CLI for divisible-good auctions, combinatorial allocation and asymmetric first-price bidding. The workspace uses microlp for linear and binary programs, Clarabel for convex quadratic optimization and Serde for JSON. No commercial solver is required.

## Run

Build with stable Rust. Each command reads one JSON object from stdin. Indices start at zero. The examples are analytical checks and a published package auction.

```sh
cargo build --release --locked
target/release/multiauct multi <<'JSON'
{"supply":1,"bids":[[[5,1]],[[5,1]]],"focal":0,"format":"discriminatory","tick":1,"delta":1,"cap":10,"draws":10000,"bootstrap":100,"seed":1}
JSON

target/release/multiauct package <<'JSON'
{"supply":[1,1],"bidders":[
  {"rule":"xor","bids":[{"quantities":[1,0],"value":28}]},
  {"rule":"xor","bids":[{"quantities":[0,1],"value":20}]},
  {"rule":"xor","bids":[{"quantities":[1,1],"value":32}]},
  {"rule":"xor","bids":[{"quantities":[1,0],"value":14}]},
  {"rule":"xor","bids":[{"quantities":[0,1],"value":12}]}
]}
JSON

echo '{"powers":[1,1,1],"procurement":true,"reserve":1,"ring":[0,1]}' | target/release/multiauct fpsb
```

For Rust callers, add the workspace library with `cargo add multiauct-core --git https://github.com/deluair/multiauct-rs`. Each module exposes `solve(Input) -> Result<Output, String>` using the corresponding JSON fields.

```rust
use multiauct_core::fpsb::{solve, Input};

fn main() -> Result<(), String> {
    let sale = solve(Input {
        powers: vec![1., 1.], reserve: 0., procurement: false,
        ring: vec![], optimize: false, steps: 512,
    })?;
    assert!((sale.competitive.expected_payment - 1./3.).abs() < 1e-9);
    Ok(())
}
```

## Identification and repricing

`multi` takes one descending schedule per bidder. Each pair is **[price per unit, additional quantity]**. Each bidder may demand at most the supply. The marginal accepted price clears the auction, ties share the residual proportionally, and excess supply clears at zero. Use consistent quantity and currency units.

The estimator combines bidder resampling in the spirit of [Hortaçsu and McAdams (2010)](https://www.journals.uchicago.edu/doi/10.1086/657948) with discrete bid deviations motivated by [Kastl (2011)](https://academic.oup.com/restud/article-abstract/78/3/974/1565689). It draws whole rival schedules independently with replacement, excluding the bidder being estimated. Every deviation faces the same draws. Candidate changes include withdrawal, one price tick in either direction, adjacent price merges and cumulative quantity changes up to `delta`.

For each deviation, let Δq denote the change in quantities filled on the original value blocks and ΔP the change in total payment. A linear program minimizes nonnegative regret ε subject to

```text
E[Δq] · v − E[ΔP] ≤ ε       for every candidate deviation
cap ≥ v₁ ≥ … ≥ vₖ ≥ v_tail ≥ 0
```

The tail covers demand beyond the observed last block. Separate programs minimize and maximize each focal value and realized gross welfare at minimum regret plus a numerical allowance of 1e-8 × supply × cap. Positive `minimum_regret` indicates a failure of exact rationalization. In the tied example, withdrawal requires v ≥ 5 and raising the bid to 6 requires v ≤ 7.

`format` selects `uniform` or `discriminatory` for estimation. Repricing holds bids fixed. Uniform revenue is clearing price times units sold. Discriminatory revenue sums accepted quantity times bid price. Aggregate bidder surplus subtracts each revenue from the welfare bounds. These calculations omit strategic rebidding.

The outer bootstrap resamples the rival pool and repeats the inner simulation. Replicate-specific seeds allow parallel execution. The two 95% percentile intervals cover the lower and upper endpoints separately. They assume exchangeable rivals and provide no joint coverage guarantee. Results depend on the deviation menu, constant marginal values within blocks and the chosen cap. This finite-deviation model does not replicate either paper's empirical specification.

## Packages and payments

`package` maximizes declared value with a binary variable per package and one capacity constraint per good. An `xor` bidder can win at most one package. An `or` bidder may win several at additive values. Supply and demands are integer counts. Package values are total integer ticks, with aggregate bids capped at 2⁴⁰ ticks.

For welfare W and winner i with accepted value Bᵢ, the Clarke pivot is W(−i) − W + Bᵢ. The solver deletes the entire bidder and reoptimizes. The VCG-nearest rule follows [Day and Cramton (2012), Example 1 and pricing rule](https://www.cramton.umd.edu/papers2005-2009/day-cramton-core-payments-for-combinatorial-auctions.pdf). For each blocking coalition C, add

```text
Σᵢ∉C pᵢ ≥ W(C) − Σᵢ∈C Bᵢ
```

Separation solves a package auction charging each participating bidder its current utility once. An LP minimizes total payment within the generated constraints and individual rationality bounds. A QP fixes that total and minimizes squared distance to VCG. Separation repeats until no violation exceeds tolerance. The published example yields welfare 48, winner pivots (14, 12) and core payments (17, 15).

Use `package::allocate` or `package::vcg` to omit later stages. Integer payments use exact welfare differences after MILP optimization. The solvers use floating-point tolerances, core payments may be fractional and tied allocations follow solver selection. Worst-case search is exponential.

## First-price equilibrium

`fpsb` assumes risk-neutral independent values with CDF Fᵢ(v) = v^(aᵢ) on [0, 1], where `powers` supplies the positive exponents. The inverse strategies satisfy

```text
(vᵢ − b) d log ∏ⱼ≠ᵢ Fⱼ(vⱼ) = db
```

Following the [boundary-value approach of Fibich and Gavish (2011)](https://www.math.tau.ac.il/~fibich/Manuscripts/BV_Method_GEB11.pdf), all types start at the reserve and reach one at a common top bid. The grid uses z = (∏ Fᵢ)^(1/A), A = Σ aᵢ. Newton elimination solves the discretized equations. Integrating the piecewise-linear bid against d(z^A) gives unconditional expected revenue.

In procurement, v = 1 − cost and `reserve` is a price ceiling. A ring tenders only its lowest cost, so its transformed exponent is the sum of member exponents. The ring appears last after the outsiders. Expected payment counts no trade as zero. The objective is expected savings against an outside cost of one.

Set `optimize` to true to maximize the objective separately in each scenario. A coarse grid brackets a golden-section search with no global certificate. Compare several mesh sizes (`steps` defaults to 512). Extreme asymmetry can cause unresolved spacing or nonconvergence. The model excludes correlated costs, internal ring transfers and entry decisions.

## Local verification

Run `scripts/verify.sh` with Git, Rust including Clippy and rustfmt, Clang and uv. It checks tracked files and hosted workflows, builds and tests in release mode, checks analytical results and SciPy optimization, then regenerates [benchmarks/results.json](benchmarks/results.json).

Median of nine in-process runs after one warmup per implementation, measured on an Apple M5 Max with Rust 1.98.1, Apple Clang 21.0.0 (`-O3`) and NumPy 2.6.0. [Raw samples, checksums and toolchain](benchmarks/results.json).

| Clearing kernel | Rust (ms) | Clang (ms) | NumPy sort (ms) | Clang / Rust | NumPy / Rust |
|---|---:|---:|---:|---:|---:|
| In-place weighted partition | 6.528 | 9.253 | 6.853 | 1.42× | 1.05× |
| Indexed price book | 0.667 | 0.742 | 6.853 | 1.11× | 10.28× |

Each sweep enumerates all 16⁴ ordered profiles of four eight-step schedules. Each schedule starts at a price from 8 through 23 and falls by one per unit. Supply is 15. Both native kernels include profile construction. NumPy sorts the same grid in one batch. The indexed path uses known price ranks, as the estimator does after preprocessing. The benchmark excludes process startup, estimation, LPs, MILPs and equilibrium solves. It measures a mathematical workload, not observed auction throughput.

[MIT license](LICENSE)
