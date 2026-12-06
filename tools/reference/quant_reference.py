"""Independent reference implementation for pw-quant's statistics.

Writes crates/pw-quant/tests/fixtures/reference.json, which the Rust test suite checks against.
Written directly from the papers with numpy/scipy, sharing no code with the Rust crate.

Usage: python tools/reference/quant_reference.py   (needs numpy and scipy)
"""

import itertools
import json
import math
import pathlib

import numpy as np
from scipy.stats import kurtosis, norm, skew

EULER = 0.5772156649015329
OUT = pathlib.Path(__file__).resolve().parents[2] / "crates/pw-quant/tests/fixtures/reference.json"


def sharpe(x):
    return x.mean() / x.std(ddof=1)


def psr(sr, bench, n, g3, g4):
    return norm.cdf((sr - bench) * math.sqrt(n - 1) / math.sqrt(1 - g3 * sr + (g4 - 1) / 4 * sr * sr))


def expected_max(n_eff, var):
    if n_eff <= 1 or var <= 0:
        return 0.0
    return math.sqrt(var) * ((1 - EULER) * norm.ppf(1 - 1 / n_eff) + EULER * norm.ppf(1 - 1 / (n_eff * math.e)))


def memmel(a, b):
    n = len(a)
    s1, s2 = sharpe(a), sharpe(b)
    rho = np.corrcoef(a, b)[0, 1]
    theta = (2 * (1 - rho) + 0.5 * (s1 * s1 + s2 * s2 - 2 * s1 * s2 * rho * rho)) / n
    z = (s1 - s2) / math.sqrt(theta)
    return {"difference": s1 - s2, "z": z, "p_value": 2 * (1 - norm.cdf(abs(z))), "correlation": rho}


def cscv(m, blocks):
    k, t = m.shape
    bounds = [(b * t // blocks, (b + 1) * t // blocks) for b in range(blocks)]
    logits, is_sr, os_sr = [], [], []
    for train in itertools.combinations(range(blocks), blocks // 2):
        test = [b for b in range(blocks) if b not in train]
        tr = np.concatenate([m[:, lo:hi] for lo, hi in (bounds[b] for b in train)], axis=1)
        te = np.concatenate([m[:, lo:hi] for lo, hi in (bounds[b] for b in test)], axis=1)
        trs = tr.mean(axis=1) / tr.std(axis=1, ddof=1)
        tes = te.mean(axis=1) / te.std(axis=1, ddof=1)
        best = int(np.argmax(trs))
        below = float((tes < tes[best]).sum())
        ties = float((tes == tes[best]).sum()) - 1
        omega = (below + 1 + ties / 2) / (k + 1)
        logits.append(math.log(omega / (1 - omega)))
        is_sr.append(trs[best])
        os_sr.append(tes[best])
    logits = np.array(logits)
    slope = np.polyfit(is_sr, os_sr, 1)[0]
    return {
        "pbo": float((logits <= 0).mean()),
        "splits": len(logits),
        "mean_logit": float(logits.mean()),
        "degradation_slope": float(slope),
        "probability_of_loss": float((np.array(os_sr) < 0).mean()),
    }


def main():
    rng = np.random.default_rng(20261012)
    days, k = 640, 8
    common = rng.normal(0, 1, days)
    trials = np.array([0.04 * i / k + 0.6 * common + rng.standard_t(5, days) for i in range(k)]) * 10_000.0

    sel = trials[k - 1]
    srs = np.array([sharpe(x) for x in trials])
    corr = np.corrcoef(trials)
    n_eff = k * k / float((corr**2).sum())
    g3, g4 = skew(sel), kurtosis(sel, fisher=False)
    bench = expected_max(n_eff, srs.var(ddof=1))

    out = {
        "trials": trials.tolist(),
        "selected": k - 1,
        "moments": {"mean": sel.mean(), "std": sel.std(ddof=1), "skew": g3, "kurtosis": g4},
        "family_sharpes": srs.tolist(),
        "effective_trials": n_eff,
        "deflated": {
            "sharpe": sharpe(sel),
            "benchmark": bench,
            "dsr": psr(sharpe(sel), bench, days, g3, g4),
            "psr_zero": psr(sharpe(sel), 0.0, days, g3, g4),
        },
        "memmel_0_7": memmel(trials[0], trials[7]),
        "pbo_8_blocks": cscv(trials, 8),
        "pbo_16_blocks": cscv(trials, 16),
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(out, default=float))
    print(f"wrote {OUT}")


if __name__ == "__main__":
    main()
