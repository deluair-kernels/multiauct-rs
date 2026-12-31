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


def solve(mode, **data):
    output = subprocess.check_output(
        ["target/release/multiauct", mode], text=True, input=json.dumps(data)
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
    # Four schedules in the exhaustive benchmark domain.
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
    for i, rival_power in enumerate([2, 1]):
        gains = (types[:, i, None] - bids) * types[:, 1 - i] ** rival_power
        assert np.max(gains.max(axis=1) - gains.diagonal()) < 1e-6


def numpy_sweep():
    top = 8 + (
        (
            np.arange(65536, dtype=np.int32)[:, None]
            >> np.arange(0, 16, 4, dtype=np.int32)
        )
        & 15
    )
    prices = (top[:, :, None] - np.arange(8, dtype=np.int32)).reshape(-1, 32)
    accepted = np.sort(prices, axis=1)[:, -15:]
    marginal = accepted[:, :1]
    tied = (prices == marginal).sum(axis=1)
    share = (accepted == marginal).sum(axis=1) * 12 // tied
    own = prices[:, :8]
    units = (own > marginal) * 12 + (own == marginal) * share[:, None]
    return list(
        map(
            int,
            [
                marginal.sum(),
                accepted.size,
                accepted.sum(),
                units.sum(),
                (units * own).sum(),
            ],
        )
    )


def main():
    packages()
    multi()
    equilibria()
    checksum = numpy_sweep()
    samples = {}
    for name, binary in [
        ("rust", "target/release/kernel"),
        ("clang", "target/reference"),
    ]:
        lines = command(binary).splitlines()
        assert len(lines) == 18
        for offset, method in [(0, "partition"), (9, "book")]:
            times = []
            for line in lines[offset : offset + 9]:
                ns, *values = map(int, line.split())
                assert values == checksum and ns > 0, (name, values, checksum)
                times.append(ns)
            samples[name + "_" + method] = times
    samples["numpy"] = []
    for _ in range(9):
        start = time.perf_counter_ns()
        values = numpy_sweep()
        samples["numpy"].append(time.perf_counter_ns() - start)
        assert values == checksum
    medians = {k: statistics.median(v) for k, v in samples.items()}
    ratios = {
        method: {
            k: medians[k] / medians["rust_" + method]
            for k in ("clang_" + method, "numpy")
        }
        for method in ("partition", "book")
    }
    cpu = platform.processor()
    if sys.platform == "darwin":
        cpu = command("sysctl", "-n", "machdep.cpu.brand_string")
    result = dict(
        measured_utc=datetime.now(timezone.utc).isoformat(),
        platform=platform.platform(),
        cpu=cpu,
        machine=platform.machine(),
        rustc=command("rustc", "-V"),
        cargo=command("cargo", "-V"),
        clang=command("clang", "--version").splitlines()[0],
        c_flags="-O3",
        python=platform.python_version(),
        numpy=np.__version__,
        scipy=scipy.__version__,
        workload="65536 clearings of 32 unit steps, supply 15",
        warmups=1,
        runs=9,
        checksum_fields=[
            "price",
            "sold",
            "pay_as_bid",
            "12xfocal_quantity",
            "12xfocal_payment",
        ],
        checksums={k: checksum for k in samples},
        samples_ns=samples,
        median_ns=medians,
        speedup_of_rust_vs=ratios,
    )
    Path("benchmarks/results.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Parity passed", checksum, medians, ratios)


if __name__ == "__main__":
    main()
