# multiauct-rs

A Rust library and CSV/JSON CLI for divisible-good auctions, combinatorial allocation and asymmetric first-price bidding. The workspace uses microlp for linear and binary programs, Clarabel for convex quadratic optimization and Serde for JSON. No commercial solver is required.

## Public data and results

The [manifest](data/MANIFEST.md) gives source files, extraction rules and checksums. The two datasets answer different questions.

### FCC Auction 107

[The FCC clock phase](https://auctiondata.fcc.gov/public/projects/auction107) ran from December 2020 to January 2021. The extract retains all 97 rounds of positive Simple bids. A book is one round, market and category. For this exercise, each quantity is a standalone order at the reported bid amount. Rank by price, fill to capacity, and set the uniform price to zero when demand falls short.

| Full history | Static replay |
|---|---:|
| Bid rows | 130,441 |
| Books | 43,834 |
| Undersubscribed books | 8,666 |
| Requested blocks | 718,230 |
| Available blocks | 551,298 |
| Filled blocks | 539,174 |
| Sum of uniform payments | $3,321,523,987,518 |
| Sum of pay-as-bid payments | $5,157,801,231,296 |

**The payment sums count the same spectrum repeatedly.** They measure a rule change on fixed orders across snapshots. The exercise omits switches, activity rules, demand processing, bidding credits and the assignment phase. Use the FCC results for actual proceeds.

```sh
cargo build --release --locked
bin=target/release/multiauct
file=data/clock_bids.csv.gz
"$bin" book "$file"
"$bin" schedules "$file" 039-PEA111-ABC
"$bin" multi-csv "$file" 039-PEA111-ABC <<'JSON'
{"focal":1,"format":"discriminatory","tick":1000,"delta":1,"cap":2500000,"draws":0,"bootstrap":199,"seed":107}
JSON
```

In round 39 of PEA111, category ABC, three orders tie for 14 blocks at $1,341,000. The focal bidder requests ten and receives 7.778 after proration. Five rivals generate 126 distinct count vectors. Under independent schedule resampling the focal bidder expects 7.927 blocks.

| Discriminatory fit, dollars per block | Endpoint | Bootstrap 95% interval |
|---|---:|---:|
| Lower | 1,343,748.62 | 1,339,999.96 – 1,367,776.63 |
| Upper | 1,345,825.22 | 1,343,058.21 – 2,500,000.00 |

The upper interval reaches the imposed cap. Focal minimum regret is zero, while two other bidders require $221.76 and $1,171.20 of slack. These are conditional estimates under the static model. Clock orders alone cannot identify the bidders’ true marginal values.

Use the same commands with a plain CSV or gzip file ending in `.gz`. Required headers are `auction,bidder,supply,price,quantity`. IDs are strings. Supply and incremental quantity must be positive 32-bit integers and price is an unsigned 32-bit tick count. Use positive prices for estimation. Supply must agree within a book. `schedules` orders bidder IDs lexicographically and merges equal-price increments within a bidder. The focal index refers to that order. Both CSV readers drop rows missing any selected field (blank, dot, NA, N/A, NaN or null). Check `dropped` before interpreting a partial book. Malformed numbers, conflicting supply and missing columns fail.

### BLP product prices

The [PyBLP automobile panel](https://github.com/jeffgortmaker/pyblp/blob/master/pyblp/data/blp_products.csv) contains 2,217 products across 20 annual markets from 1971 through 1990. This descriptive OLS regression uses the source units with an intercept. It estimates conditional price associations. No demand inversion or causal instrument assumptions enter the calculation.

```sh
target/release/multiauct regress data/blp_products.csv <<'JSON'
{"y":"prices","x":["hpwt","air","mpd","space","trend"],"cluster":"market_ids","hac_lags":4,"bootstrap":999,"seed":107}
JSON
```

| Term | Estimate | HC3 SE | Year CRV1 SE | Year CRV3 SE |
|---|---:|---:|---:|---:|
| Intercept | 3.3065 | 1.1578 | 2.6374 | 3.4464 |
| hpwt | 28.3044 | 2.2336 | 4.0975 | 5.2020 |
| air | 9.9855 | 0.4287 | 0.5419 | 0.5633 |
| mpd | −2.8675 | 0.2537 | 0.4150 | 0.5312 |
| space | −0.9282 | 0.5251 | 1.0287 | 1.2693 |
| trend | 0.1966 | 0.0227 | 0.0524 | 0.0725 |

The design has rank six and maximum leverage 0.02454. For horsepower per weight, the year jackknife SE exceeds twice the HC3 estimate. Twenty clusters warrant caution about asymptotic inference.

`regress` uses an SVD cutoff of ε × max(rows, columns) × largest singular value. A deficient design returns minimum-norm coefficients and their SEs. Aliased coefficients lack separate identification. HC0–HC3 are always attempted. Optional `cluster` adds one-way CRV1 with G/(G−1) × (n−1)/(n−rank), CRV2 with the symmetric inverse square root adjustment, and CRV3 with (G−1)/G times the sum of squared leave-group-out changes about the full fit. Unit leverage or singular deletion adjustments appear under `unavailable`. Optional `hac_lags` uses Bartlett weights in retained row order without a degrees-of-freedom correction. The four-lag calculation here tests implementation parity only, since products lack a natural time ordering within year. Positive `bootstrap` requests at least two fixed-design wild draws with raw residuals and Rademacher signs shared within cluster when specified. These regression SEs do not apply to valuation endpoints.

## JSON and library examples

Each solver command reads one JSON object from stdin. Indices start at zero. The examples are analytical checks and a published package auction.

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

The estimator combines bidder resampling in the spirit of [Hortaçsu and McAdams (2010)](https://www.journals.uchicago.edu/doi/10.1086/657948) with discrete bid deviations motivated by [Kastl (2011)](https://academic.oup.com/restud/article-abstract/78/3/974/1565689). It draws whole rival schedules independently with replacement, excluding the bidder being estimated. Every deviation faces the same draws. Candidate changes include withdrawal, one price tick in either direction, adjacent price merges, dropping a suffix and cumulative quantity changes up to `delta`. Duplicate price histograms are evaluated once.

Positive `draws` enables Monte Carlo. With `draws: 0` and at most nine rivals, enumerate count vectors summing to the rival count r, weighting each by r! / (rʳ ∏ cᵢ!). This integrates the empirical inner distribution exactly up to rounding. The outer bootstrap still resamples rival pools. The output includes observed fills, expected focal block fills, deviation count and profiles per fit.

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

The full solver factors independent groups of bidders connected by feasible bids on shared goods. It reports component and cut counts, total core revenue and the sum of positive final separation residuals in ticks. With at most one positive-utility winner, the pivot inequalities suffice.

Use `package::allocate` or `package::vcg` to omit later stages. Integer payments use exact welfare differences after MILP optimization. The solvers use floating-point tolerances, core payments may be fractional and tied allocations follow solver selection. Worst-case search is exponential.

## First-price equilibrium

`fpsb` assumes risk-neutral independent values with CDF Fᵢ(v) = v^(aᵢ) on [0, 1], where `powers` supplies the positive exponents. The inverse strategies satisfy

```text
(vᵢ − b) d log ∏ⱼ≠ᵢ Fⱼ(vⱼ) = db
```

Following the [boundary-value approach of Fibich and Gavish (2011)](https://www.math.tau.ac.il/~fibich/Manuscripts/BV_Method_GEB11.pdf), all types start at the reserve and reach one at a common top bid. The grid uses z = (∏ Fᵢ)^(1/A), A = Σ aᵢ. Newton elimination solves the discretized equations. Integrating the piecewise-linear bid against d(z^A) gives unconditional expected revenue.

In procurement, v = 1 − cost and `reserve` is a price ceiling. A ring tenders only its lowest cost, so its transformed exponent is the sum of member exponents. The ring appears last after the outsiders. Expected payment counts no trade as zero. The objective is expected savings against an outside cost of one.

Set `optimize` to true to maximize the objective separately in each scenario. A coarse grid brackets a golden-section search with no global certificate. Compare several mesh sizes (`steps` defaults to 512). The `max_grid_regret` diagnostic compares every sampled inverse type with its best alternate mesh bid using monotone best responses. A small grid regret cannot rule out profitable off-grid deviations. Extreme asymmetry can cause unresolved spacing or nonconvergence. The model excludes correlated costs, internal ring transfers and entry decisions.

## Local verification and measured performance

Run `./scripts/verify.sh` on Apple Silicon with stable Rust, rustfmt, Clippy, Clang, and Python with NumPy, SciPy, pandas and statsmodels. The script uses `/tmp/sota-venv/bin/python` if available and falls back to `python3`. Set `PYTHON` to an absolute interpreter path to override it. R runs whenever `Rscript` is on PATH. The local gate checks tracked artifacts, dataset hashes and dimensions, formatting, release builds, analytical examples, randomized small MILPs against enumeration, statistical references and timing parity. It refreshes [results.json](benchmarks/results.json) and the table below. No hosted CI is used.

Each run clears **1,402,688** resampled books. NumPy PCG64 with seed 107 draws 32 independent multinomial count vectors per book, each resampling the observed number of bidders with replacement. All engines use identical counts and precomputed demand at each ranked row. Only the scan, rationed aggregate fills, two payment calculations and reduction are timed. Native implementations process eight draws per tile and use the same contiguous book partitions. Four-worker timings include starting and joining three additional threads. NumPy and base R vectorize over books grouped by bidder count. Startup, parsing, sorting, random draws and layout conversion are excluded throughout.

<!-- measured:start -->
Apple M4, arm64, 1.101.0 Rust with native CPU tuning, Apple clang version 21.0.0 (clang-2100.5.3.3) with `-O3 -mcpu=native`. One warmup and nine timed runs per variant. Ratios divide the row median by the indicated Rust median.

| Engine | Median ms | vs Rust serial | vs Rust 4 workers | Max absolute checksum error |
|---|---:|---:|---:|---:|
| Rust serial | 0.984125 | 1.00× | 2.60× | 0 |
| Clang serial | 1.644000 | 1.67× | 4.34× | 0 |
| Rust 4 workers | 0.378500 | 0.38× | 1.00× | 0 |
| Clang 4 workers | 0.520000 | 0.53× | 1.37× | 0 |
| Python 3.12.13 / NumPy 2.6.0 | 7.461292 | 7.58× | 19.71× | 0 |
| Rscript (R) version 4.6.2 (2026-10-29) | 58.608055 | 59.55× | 154.84× | 0 |
<!-- measured:end -->

All six variants sum to **16,107,687** blocks, **$92,218,440,471,450** uniform revenue and **$155,618,236,151,817** discriminatory revenue. Integer totals are below 2⁵³. Every timed run must match exactly. The BLP coefficient and analytic SE checks use a separate absolute tolerance of 1e−10. Raw samples, host, compiler flags, library versions, checksums and empirical estimates are in the JSON file.

The measured speedups apply to the prepared one-step clearing kernel. They do not establish speedups for data ingestion, valuation LPs, package pricing, the equilibrium solver or commercial MILP software. Thread scheduling affects submillisecond timings.

[Codebase ledger](docs/CODEBASE_LEDGER.md) · [MIT license](LICENSE)
