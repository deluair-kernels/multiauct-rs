"""In-process kernel parity and independent auction checks. Run via scripts/verify.sh."""

import json
import platform
import statistics
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

import numpy as np
import scipy
from scipy.optimize import linprog, minimize

if not __debug__:
    raise RuntimeError("verification requires Python assertions")


def command(*args):
    return subprocess.check_output(args, text=True).strip()


def solve(mode, *args, **data):
    output = subprocess.check_output(
        ["target/release/multiauct", mode, *args], text=True, input=json.dumps(data)
    )
    return json.loads(output)


def packages():
    # Day & Cramton (2012), Example 1. Also group the two local bids.
    bids = [
        dict(quantities=q, value=v)
        for q, v in [
            ([1, 0], 28),
            ([0, 1], 20),
            ([1, 1], 32),
            ([1, 0], 14),
            ([0, 1], 12),
        ]
    ]
    bidders = [dict(rule="xor", bids=[b]) for b in bids]
    result = solve("package", supply=[1, 1], bidders=bidders)
    assert result["welfare"] == 48 and result["vcg"] == [14, 12, 0, 0, 0]
    assert result["allocation"] == [[0], [0], [], [], []] and result["cuts"] == 1
    bounds = [(14, 28), (12, 20)]
    lp = linprog([1, 1], A_ub=[[-1, -1]], b_ub=[-32], bounds=bounds)
    assert lp.success and lp.fun == 32
    qp = minimize(
        lambda p: np.sum((p - [14, 12]) ** 2),
        lp.x,
        method="SLSQP",
        bounds=bounds,
        constraints={"type": "eq", "fun": lambda p: sum(p) - lp.fun},
    )
    assert qp.success
    np.testing.assert_allclose(result["core"], [*qp.x, 0, 0, 0], atol=1e-7, rtol=0)
    for rule, optimum in [("or", 48), ("xor", 40)]:
        grouped = [dict(rule=rule, bids=bids[:2]), *bidders[2:]]
        assert solve("package", supply=[1, 1], bidders=grouped)["welfare"] == optimum


def multi():
    # Analytical one-unit tie. Withdrawal and a one-tick jump bound v.
    for fmt in ["uniform", "discriminatory"]:
        result = solve(
            "multi",
            supply=1,
            bids=[[[5, 1]], [[5, 1]]],
            focal=0,
            format=fmt,
            draws=10000,
            bootstrap=10,
            seed=1,
            cap=10,
            tick=1,
            delta=1,
        )
        b = result["focal_bounds"][0]
        for key, expected in [
            ("interval", [5, 7]),
            ("lower_ci95", [5, 5]),
            ("upper_ci95", [7, 7]),
        ]:
            np.testing.assert_allclose(b[key], expected, atol=1e-6, rtol=0)
        np.testing.assert_allclose(result["minimum_regret"], 0, atol=1e-9)
    # Multi-step reproducibility and fixed-bid repricing.
    schedules = [[[p - j, 1] for j in range(8)] for p in [8, 12, 16, 20]]
    args = dict(
        supply=15,
        bids=schedules,
        focal=2,
        format="discriminatory",
        draws=256,
        bootstrap=16,
        seed=17,
        cap=32,
        tick=1,
        delta=1,
    )
    result = solve("multi", **args)
    assert result == solve("multi", **args)
    prices = sorted([p for schedule in schedules for p, _ in schedule], reverse=True)
    for key, rev in [
        ("uniform", 15 * prices[14]),
        ("discriminatory", sum(prices[:15])),
    ]:
        assert result[key]["revenue"] == rev
        np.testing.assert_allclose(
            result[key]["bidder_surplus"], np.array(result["gross_welfare"]) - rev
        )


def equilibria():
    optimum = solve("fpsb", powers=[1, 1], reserve=0, optimize=True)["competitive"]
    np.testing.assert_allclose(
        [optimum["reserve"], optimum["objective"]], [0.5, 5 / 12], atol=1e-6
    )
    result = solve("fpsb", powers=[1, 1, 1], reserve=1, procurement=True, ring=[0, 1])
    np.testing.assert_allclose(
        result["competitive"]["expected_payment"], 0.5, atol=1e-9
    )
    sale = solve("fpsb", powers=[1, 2], reserve=0)["competitive"]
    np.testing.assert_allclose(
        result["ring"]["expected_payment"], 1 - sale["objective"], atol=1e-9
    )
    # Each inverse type must prefer its bid to any other bid on the mesh.
    bids = np.array([p["bid"] for p in sale["curve"]])
    types = np.array([p["types"] for p in sale["curve"]])
    largest = 0
    for i, rival_power in enumerate([2, 1]):
        gains = (types[:, i, None] - bids) * types[:, 1 - i] ** rival_power
        largest = max(largest, np.max(gains.max(axis=1) - gains.diagonal()))
    assert largest < 1e-6 and abs(largest - sale["max_grid_regret"]) < 1e-12


def enumeration():
    from itertools import product

    rng = np.random.default_rng(53)
    for case in range(18):
        capacity = [2, 1, 1]
        bidders = []
        for i in range(5):
            bids = []
            for _ in range(2):
                q = rng.integers(0, 2, size=3)
                if not q.any():
                    q[i % 3] = 1
                bids.append(dict(quantities=q.tolist(), value=int(rng.integers(1, 40))))
            bidders.append(dict(rule="or" if i % 2 else "xor", bids=bids))
        output = solve("package", supply=capacity, bidders=bidders)
        # Enumerate every feasible allocation and every possible blocking bidder set.
        options = [
            [(), (0,), (1,)] + ([(0, 1)] if b["rule"] == "or" else []) for b in bidders
        ]
        feasible = []
        for chosen in product(*options):
            bids = [bidders[i]["bids"][j] for i, idx in enumerate(chosen) for j in idx]
            if all(
                sum(b["quantities"][k] for b in bids) <= limit
                for k, limit in enumerate(capacity)
            ):
                feasible.append(
                    (
                        sum(1 << i for i, v in enumerate(chosen) if v),
                        sum(b["value"] for b in bids),
                    )
                )
        worth = [max(v for m, v in feasible if m & ~c == 0) for c in range(32)]
        assert output["welfare"] == worth[-1]
        values = np.array(
            [
                sum(b["bids"][j]["value"] for j in chosen)
                for b, chosen in zip(bidders, output["allocation"])
            ]
        )
        pivot = [worth[31 ^ (1 << i)] - worth[-1] + v for i, v in enumerate(values)]
        assert pivot == output["vcg"]
        outside = np.array(
            [[int(not (c >> i) & 1) for i in range(5)] for c in range(32)]
        )
        required = worth - (1 - outside) @ values
        p = np.array(output["core"])
        assert (outside @ p - required).min() >= -1e-7
        lp = linprog(
            np.ones(5), A_ub=-outside, b_ub=-required, bounds=list(zip(pivot, values))
        )
        assert (
            lp.success
            and abs(lp.fun - p.sum()) < 1e-7
            and output["blocking_gain"] <= 1e-7
        )


def empirical():
    import pandas as pd
    import statsmodels.api as sm

    path = "data/blp_products.csv"
    spec = dict(
        y="prices",
        x=["hpwt", "air", "mpd", "space", "trend"],
        cluster="market_ids",
        hac_lags=4,
        bootstrap=999,
        seed=107,
    )
    fit = solve("regress", path, **spec)
    d = pd.read_csv(path)
    x = sm.add_constant(d[spec["x"]]).to_numpy()
    y = d.prices.to_numpy()
    groups = d.market_ids.to_numpy()
    model = sm.OLS(y, x).fit()
    expected = {
        k: model.get_robustcov_results(cov_type=k).bse
        for k in ["HC0", "HC1", "HC2", "HC3"]
    }
    expected["HAC"] = model.get_robustcov_results(
        cov_type="HAC", maxlags=4, use_correction=False
    ).bse
    expected["CRV1"] = model.get_robustcov_results(
        cov_type="cluster", groups=groups
    ).bse
    inverse = np.linalg.pinv(x)
    cr2, cr3 = [], []
    for g in np.unique(groups):
        idx = groups == g
        # Direct observation-space adjustment and full leave-one-market-out refits.
        m = np.eye(idx.sum()) - x[idx] @ inverse[:, idx]
        l, v = np.linalg.eigh(m)
        cr2.append(inverse[:, idx] @ v @ ((v.T @ model.resid[idx]) / np.sqrt(l)))
        cr3.append(np.linalg.lstsq(x[~idx], y[~idx], rcond=None)[0] - model.params)
    expected["CRV2"] = np.linalg.norm(cr2, axis=0)
    expected["CRV3"] = np.linalg.norm(cr3, axis=0) * np.sqrt((len(cr3) - 1) / len(cr3))
    diffs = {k: float(np.max(np.abs(fit["se"][k] - v))) for k, v in expected.items()}
    diffs["coefficients"] = float(np.max(np.abs(fit["coefficients"] - model.params)))
    assert max(diffs.values()) < 1e-10, diffs
    assert fit == solve("regress", path, **spec)
    cfg = dict(
        focal=1,
        format="discriminatory",
        tick=1000,
        delta=1,
        cap=2500000,
        draws=0,
        bootstrap=199,
        seed=107,
    )
    key = "039-PEA111-ABC"
    result = solve("multi-csv", "data/clock_bids.csv.gz", key, **cfg)
    # Direct ordered bootstrap over five rival schedules, including ties.
    book = solve("schedules", "data/clock_bids.csv.gz", key)
    from itertools import product

    price, quantity = book["bids"].pop(cfg["focal"])[0]
    fills = []
    for draw in product(book["bids"], repeat=5):
        above = sum(q for [(p, q)] in draw if p > price)
        tied = sum(q for [(p, q)] in draw if p == price)
        fills.append(
            quantity * np.clip((book["supply"] - above) / (quantity + tied), 0, 1)
        )
    assert abs(result["expected_focal_fills"][0] - np.mean(fills)) < 1e-10
    assert (
        result["profiles_per_fit"] == 126
        and abs(sum(result["realized_quantities"]) - 14) < 1e-12
    )
    return dict(
        blp_spec=spec,
        blp=fit,
        blp_max_abs_errors=diffs,
        fcc_key=key,
        fcc_spec=cfg,
        fcc=result,
    )


def edges():
    tmp = Path("target/missing.csv")
    tmp.write_text(
        "auction,bidder,price,quantity,supply\nA,b,5,1,3\nA,b,5,1,3\nA,a,,1,3\nA,c,NaN,1,3\n"
    )
    assert solve("book", str(tmp)) == dict(
        rows=2,
        dropped=2,
        books=1,
        undersubscribed=1,
        demand=2,
        capacity=3,
        sold=2,
        uniform=0,
        discriminatory=10,
    )
    assert solve("schedules", str(tmp), "A")["bids"] == [[[5, 2]]]
    tmp.write_text("y,x,g\n1,0,a\n3,1,a\n4,2,b\nNA,3,b\n7,3,b\n5,NaN,b\n")
    fit = solve("regress", str(tmp), y="y", x=["x", "x"], cluster="g", hac_lags=0)
    assert fit["rank"] == 2 and fit["dropped"] == 2
    np.testing.assert_allclose(
        fit["coefficients"],
        np.linalg.lstsq([[1, i, i] for i in range(4)], [1, 3, 4, 7], rcond=None)[0],
        atol=1e-12,
    )
    np.testing.assert_allclose(fit["se"]["HC0"], fit["se"]["HAC"], atol=1e-12)
    tmp.write_text("y,x,g\n1,0,a\n3,0,a\n4,0,a\n7,1,b\n")
    fit = solve("regress", str(tmp), y="y", x=["x"], cluster="g")
    assert set(fit["unavailable"]) == {"HC2", "HC3", "CRV2", "CRV3"}
    assert solve("fpsb", powers=[1, 2], reserve=1)["competitive"]["curve"] == []
    for mode, kwargs in [
        ("fpsb", dict(powers=[1, 1, 1], reserve=1, procurement=True, ring=[0, 0])),
        (
            "package",
            dict(
                supply=[1],
                bidders=[dict(rule="xor", bids=[dict(quantities=[0], value=1)])],
            ),
        ),
    ]:
        p = subprocess.run(
            ["target/release/multiauct", mode],
            input=json.dumps(kwargs),
            capture_output=True,
            text=True,
        )
        assert p.returncode == 2 and p.stderr and not p.stdout


def prepare():
    import pandas as pd

    d = pd.read_csv("data/clock_bids.csv.gz", dtype={"bidder": str})
    assert d.equals(
        d.sort_values(
            ["auction", "price", "bidder"], ascending=[True, False, True]
        ).reset_index(drop=True)
    )
    length = d.groupby("auction", sort=False).size().to_numpy()
    end = length.cumsum()
    start = end - length
    price, quantity, supply = (d[c].to_numpy() for c in ["price", "quantity", "supply"])
    rng = np.random.default_rng(107)
    counts = np.empty((len(d), 32), dtype="u1")
    blocks = []
    for n in np.unique(length):
        first = start[length == n]
        indices = first[:, None] + np.arange(n)
        counts[indices] = rng.multinomial(
            n, np.full(n, 1 / n), (len(first), 32)
        ).transpose(0, 2, 1)
        ranks = [
            (quantity[i, None].astype("i4") * counts[i], price[i, None])
            for i in indices.T
        ]
        blocks.append((supply[first, None].astype("i4"), ranks))
    counts.tofile("target/counts.bin")
    with open("target/books.txt", "w") as f:
        print(len(start), len(d), file=f)
        for i, j in zip(start, end):
            print(j, supply[i], file=f)
            for k in range(i, j):
                print(price[k], quantity[k], file=f)
    # Oracle for the observed capacity replay, with excess supply clearing at zero.
    observed = json.loads(
        command("target/release/multiauct", "book", "data/clock_bids.csv.gz")
    )
    q = d.groupby("auction", sort=False).quantity.cumsum().to_numpy()
    take = np.minimum(quantity, (supply - q + quantity).clip(min=0))
    assert observed == dict(
        books=len(start),
        rows=len(d),
        dropped=0,
        demand=quantity.sum(),
        undersubscribed=(q[end - 1] < supply[start]).sum(),
        capacity=supply[start].sum(),
        sold=take.sum(),
        uniform=(price * supply * ((q >= supply) & (take > 0))).sum(),
        discriminatory=(price * take).sum(),
    )
    return blocks, observed


def numpy_sweep(blocks):
    sold = uniform = pay = 0
    for supply, ranks in blocks:
        left = supply
        for q, price in ranks:
            take = np.minimum(q, left)
            left = left - take
            pay += (price * take).sum()
            uniform += ((price * supply) * ((left == 0) & (take > 0))).sum()
        sold += (supply - left).sum()
    return list(map(int, [sold, uniform, pay]))


def report_table():
    data = json.loads(Path("benchmarks/results.json").read_text())
    ms = data["median_ms"]
    rows = [
        f"{data['cpu']}, {data['machine']}, {data['rustc'].split()[1]} Rust with native CPU tuning, {data['clang']} with `-O3 -mcpu=native`. One warmup and nine timed runs per variant. Ratios divide the row median by the indicated Rust median.",
        "",
        "| Engine | Median ms | vs Rust serial | vs Rust 4 workers | Max absolute checksum error |",
        "|---|---:|---:|---:|---:|",
    ]
    labels = {
        "rust_serial": "Rust serial",
        "clang_serial": "Clang serial",
        "rust": "Rust 4 workers",
        "clang": "Clang 4 workers",
        "numpy": f"Python {data['python']} / NumPy {data['numpy']}",
        "R": data["R"],
    }
    for k, label in labels.items():
        if k in ms:
            rows.append(
                f"| {label} | {ms[k]:.6f} | {ms[k] / ms['rust_serial']:.2f}× | {ms[k] / ms['rust']:.2f}× | {data['max_abs_diff_vs_rust'][k]} |"
            )
    readme = Path("README.md")
    start, end = "<!-- measured:start -->", "<!-- measured:end -->"
    before, rest = readme.read_text().split(start)
    _, after = rest.split(end)
    readme.write_text(before + start + "\n" + "\n".join(rows) + "\n" + end + after)


def main():
    import hashlib
    import shutil
    import pandas as pd

    import statsmodels

    edges()
    enumeration()
    findings = empirical()
    packages()
    multi()
    equilibria()
    blocks, observed = prepare()
    checksum = numpy_sweep(blocks)
    engines = {
        "rust": ["target/release/kernel", "4"],
        "clang": ["target/reference", "4"],
        "rust_serial": ["target/release/kernel", "1"],
        "clang_serial": ["target/reference", "1"],
    }
    if shutil.which("Rscript"):
        engines["R"] = ["Rscript", "--vanilla", "benchmarks/reference.R"]
    samples, checksums = {}, {}
    for name, args in engines.items():
        samples[name] = []
        for line in command(*args).splitlines():
            ns, *values = map(int, line.split())
            assert values == checksum and ns > 0, (name, values, checksum)
            samples[name].append(ns)
            checksums[name] = values
        assert len(samples[name]) == 9
    samples["numpy"] = []
    for _ in range(9):
        start = time.perf_counter_ns()
        values = numpy_sweep(blocks)
        samples["numpy"].append(time.perf_counter_ns() - start)
        assert values == checksum
        checksums["numpy"] = values
    medians = {k: statistics.median(v) / 1e6 for k, v in samples.items()}
    ratios = {k: v / medians["rust"] for k, v in medians.items()}
    cpu = platform.processor()
    if sys.platform == "darwin":
        cpu = command("sysctl", "-n", "machdep.cpu.brand_string")
    hashes = {
        str(p): hashlib.sha256(p.read_bytes()).hexdigest()
        for p in [*sorted(Path("data").glob("*.csv*")), Path("target/counts.bin")]
    }
    result = dict(
        findings=findings,
        statsmodels=statsmodels.__version__,
        measured_utc=datetime.now(timezone.utc).isoformat(),
        platform=platform.platform(),
        cpu=cpu,
        machine=platform.machine(),
        rustc=command("rustc", "-V"),
        cargo=command("cargo", "-V"),
        clang=command("clang", "--version").splitlines()[0],
        c_flags="-O3 -mcpu=native -pthread -Wall -Wextra -Werror",
        rust_flags="-C target-cpu=native",
        python=platform.python_version(),
        numpy=np.__version__,
        scipy=scipy.__version__,
        pandas=pd.__version__,
        R=command("Rscript", "--version") if "R" in engines else None,
        workload="FCC 107 sorted one-step bootstrap, 32 resamples per book, PCG64 seed 107",
        sha256=hashes,
        observed=observed,
        scenarios=32 * observed["books"],
        warmups=1,
        runs=9,
        checksum_fields=["sold", "uniform", "discriminatory"],
        checksums=checksums,
        samples_ns=samples,
        median_ms=medians,
        workers=dict(rust=4, clang=4, rust_serial=1, clang_serial=1),
        speedup_of_rust_vs=ratios,
        speedup_of_serial_rust_vs={
            k: v / medians["rust_serial"] for k, v in medians.items()
        },
        max_abs_diff_vs_rust={
            k: max(abs(a - b) for a, b in zip(v, checksums["rust"]))
            for k, v in checksums.items()
        },
    )
    Path("benchmarks/results.json").write_text(json.dumps(result, indent=2) + "\n")
    report_table()
    print("Parity passed", checksum, medians, ratios)


if __name__ == "__main__":
    main()
