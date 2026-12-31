# Codebase ledger

## Module map

| Source | Responsibility and invariants |
|---|---|
| `crates/multiauct-core/src/clear.rs` | In-place three-way weighted selection and indexed demand books. Divide a tied block in proportion to demand. Return zero clearing price under excess supply. |
| `multi.rs` | Whole-schedule resampling with paired deviations. LP variables represent nonincreasing block values, including a tail. Bootstrap streams depend on replicate index. Repricing preserves allocation. |
| `package.rs` | Binary capacity and XOR constraints. OR separation charges utility once. Recompute integer welfare and feasibility, delete winners individually, separate coalitions and project onto the minimum-revenue face. |
| `fpsb.rs` | Power-CDF boundary-value equations, Newton elimination, bid integration and reserve search. Procurement merges ring exponents under independence. |
| `crates/multiauct-cli/src` | JSON dispatcher and in-process timing binary. |
| `benchmarks/` | Clang reference, NumPy sorting oracle, SciPy pricing cross-check and [raw timings](../benchmarks/results.json). |

## VERIFIED · 2026-12-30 America/New_York

`scripts/verify.sh` exited 0 on macOS arm64. Formatting, release Clippy with warnings denied, locked build, Cargo release doctest, parity and workflow exclusion passed.

- [Day and Cramton, Example 1](https://www.cramton.umd.edu/papers2005-2009/day-cramton-core-payments-for-combinatorial-auctions.pdf) recovered welfare 48, VCG (14, 12), core (17, 15). Grouping the local bids gave OR welfare 48 and XOR welfare 40.
- The analytical one-unit tie with price 5 and tick 1 returned [5, 7] within 1e-6 under each format. Repeated seeded multi-step estimates matched. Welfare less revenue equaled aggregate surplus.
- Two independent uniform bidders yielded revenue 1/3 without a reserve and 5/12 at the optimized reserve of 1/2 within 1e-6. The asymmetric mesh passed unilateral deviation checks. The transformed ring payment matched the complementary sale.
- Across 65,536 profiles, both native methods and NumPy summed to (828696, 983040, 15677064, 2949120, 47031192) for price, sold units, discriminatory revenue, 12 times focal quantity and 12 times focal payment. Twelve clears the denominators for ties of up to four bidders.

## Scope · 2026-12-30

Finite deviations identify a restricted model. Percentile coverage under dependence, equilibrium rebidding after a rule change and regulator-scale MILP throughput remain unverified. The [README](../README.md) records model restrictions, numerical limitations and primary references.
