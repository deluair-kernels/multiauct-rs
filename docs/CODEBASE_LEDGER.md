# Codebase ledger

## Local release audit · 2026-12-31

Baseline `78e98cb` had two synthetic sweeps, no native table reader, Monte Carlo inner integration only, repeated bootstrap preprocessing, repeated winner allocation for welfare, a single connected pricing model, and one Rust doctest. The release profile already selected optimization level 3, fat LTO and a single codegen unit. The previous verification script compiled the C reference without native CPU tuning and lacked R. The v2 comparison replaces that timing workload and retains analytical examples as correctness checks.

| Path | Responsibility and checks |
|---|---|
| [data/MANIFEST.md](../data/MANIFEST.md), [extract.py](../scripts/extract.py) | Public FCC source ZIP digest and deterministic projection, staged PyBLP products and file hashes. Verification checks committed table widths, row counts and hashes locally. |
| [book.rs](../crates/multiauct-core/src/book.rs) | Parse plain and gzip CSV by column name. Report dropped rows, reject inconsistent capacity and overflow, recover sorted bidder schedules. Prepare 32 resamples of each one-step book and reduce in eight-draw tiles with scoped workers. Aggregate payments are invariant to within-price order. |
| [clear.rs](../crates/multiauct-core/src/clear.rs) | Weighted three-way partition and aligned histograms. Proportional marginal rationing, zero price under slack supply. Tested across 4,096 price configurations at five capacities. |
| [multi.rs](../crates/multiauct-core/src/multi.rs) | Build focal price ranks and unique deviations once, share across bootstrap workers. Pair fill and cost differences before accumulation. One observed allocation supplies welfare weights. Exact count integration for up to nine rivals, seeded Monte Carlo otherwise. Report quantities, minimum regret, marginal endpoints and separate bootstrap intervals. |
| [package.rs](../crates/multiauct-core/src/package.rs) | Keep all bids of each bidder together when splitting independent markets. Check integer capacity, exclusivity and welfare. Delete winners for Clarke pivots. Charge OR utility once during separation. LP minimizes revenue and Clarabel projects onto that face. Report cuts and residuals. |
| [fpsb.rs](../crates/multiauct-core/src/fpsb.rs) | Power-CDF collocation, structured Newton elimination with singularity and monotonicity checks, reserve search and independent-cost ring transformation. Monotone best-response search measures grid regret. |
| [regression.rs](../crates/multiauct-core/src/regression.rs) | Truncated SVD fits descriptive OLS. Leverage, effective rank, retained condition number, RSS, HC0–3, Bartlett HAC, CRV1–3 and fixed-design wild bootstrap SEs. Use rank-sized cluster matrices. Suppress undefined adjustments. |
| [CLI](../crates/multiauct-cli/src/main.rs), [kernel](../crates/multiauct-cli/src/bin/kernel.rs) | JSON solvers and CSV entry points. The timing binary prepares inputs before warmup and times only the in-memory replay. |
| [Rust integration tests](../crates/multiauct-core/tests/invariants.rs), [check.py](../benchmarks/check.py) | Analytical tie bounds, exact multi-step fills, seeded repeatability, observed payment identities, Day–Cramton pricing, 18 mixed OR/XOR auction enumerations with all coalition constraints, disconnected components, reserve and ring checks, full-grid payoff comparisons, rank deficiency, missing data and invalid input. |
| [reference.c](../benchmarks/reference.c), [reference.R](../benchmarks/reference.R), [results.json](../benchmarks/results.json) | Same draws in C, Rust, R and NumPy. Compare serial and four-worker native kernels. Require exact equality of all three integer sums in every measured run. Record timings and regenerate the README comparison. |

## Verification evidence

Run [scripts/verify.sh](../scripts/verify.sh) at the repository root. Local checks use no hosted workflows. The FCC point estimate checks 126 weighted rival compositions against all 3,125 ordered draws. The replay uses 130,441 retained bids in 43,834 books and 1,402,688 bootstrap scenarios. The BLP regression checks coefficients, HC0–3, HAC and CRV1 against statsmodels, CRV2 against observation-space eigendecomposition and CRV3 against 20 deletion refits. Absolute tolerance is 1e−10. Bootstrap reproducibility is checked separately.

The public clock extract supports static sensitivity exercises only. The model does not implement the FCC clock protocol, strategic rebidding, joint endpoint coverage or correlated bidder costs. MILP optimality is subject to floating-point solver tolerances. Connected market search can be exponential. Grid regret applies only to the mesh. The replay benchmark excludes solver, I/O and preprocessing costs.
