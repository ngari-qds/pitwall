//! The local harness: runs a Python alpha on synthetic data with your own Python and NumPy, the
//! way BRAIN would call it, so its runtime failures show here instead of after a simulation.
//!
//! Each field the alpha reads gets a read-only `float32` array of shape `(days, instruments)`
//! (with a few NaNs, the way BRAIN's data has them), whose history grows from one day up to the
//! lookback (the warm-up window) while the universe grows part-way through, so `store.extend` is
//! exercised. Every day's return is checked: a NumPy array, `float32`, one value per instrument.
//! Nothing leaves your machine; the alpha runs in a throwaway folder with `python -I`.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// What the harness was asked to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HarnessOptions {
    /// Days of history the alpha may see (BRAIN's `lookback` setting).
    pub lookback: u32,
    /// Days the alpha is called for.
    pub days: u32,
    /// Instruments at the start; the universe grows by a fifth half-way.
    pub instruments: u32,
    /// The longest the run may take.
    pub timeout_secs: u64,
    /// The Python to use (empty: `PITWALL_PYTHON`, then `python3`, then `python`).
    pub python: String,
}

impl Default for HarnessOptions {
    fn default() -> Self {
        Self {
            lookback: 20,
            days: 40,
            instruments: 50,
            timeout_secs: 60,
            python: String::new(),
        }
    }
}

/// The first failure the run met.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessError {
    /// `python`, `numpy`, `syntax`, `exception`, `dtype`, `shape`, `type`, `readonly`, `extend`,
    /// `warmup`, `timeout`.
    pub kind: String,
    pub message: String,
    /// The day it happened (0-based), when it happened in a call.
    pub day: Option<u32>,
    /// The line of the alpha it happened on, when known.
    pub line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessReport {
    pub ok: bool,
    pub python: Option<String>,
    pub numpy: Option<String>,
    /// Days the alpha was called and returned a good vector.
    pub days_run: u32,
    pub mean_ms: Option<f64>,
    pub max_ms: Option<f64>,
    /// Share of NaN in the last vector returned.
    pub nan_share: Option<f64>,
    pub error: Option<HarnessError>,
    /// Things worth knowing that did not fail the run (a constant vector, all NaN…).
    pub warnings: Vec<String>,
}

impl HarnessReport {
    fn failed(kind: &str, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            python: None,
            numpy: None,
            days_run: 0,
            mean_ms: None,
            max_ms: None,
            nan_share: None,
            error: Some(HarnessError {
                kind: kind.into(),
                message: message.into(),
                day: None,
                line: None,
            }),
            warnings: Vec::new(),
        }
    }
}

const BRAIN_INIT: &str = "";

const BRAIN_ALPHAS: &str = r#""""Pitwall's stand-in for BRAIN's `brain.alphas`: it records the decorated function and what
its decorator declares (`@alpha` or `@alpha(data=[...], store=[...])`)."""
registered = []
declared = []


def alpha(fn=None, *, data=None, store=None):
    def wrap(f):
        registered.append(f)
        declared.append({"data": list(data or []), "store": list(store or [])})
        return f

    if callable(fn):
        return wrap(fn)
    return wrap
"#;

const DRIVER: &str = r#"import json
import os
import sys
import time
import traceback

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
opts = json.loads(sys.argv[1])
out = {"ok": False, "python": sys.version.split()[0], "numpy": None, "daysRun": 0, "meanMs": None,
       "maxMs": None, "nanShare": None, "error": None, "warnings": []}


def done(kind=None, message="", day=None, line=None):
    if kind:
        out["error"] = {"kind": kind, "message": message, "day": day, "line": line}
    else:
        out["ok"] = True
    print("PITWALL-HARNESS " + json.dumps(out))
    sys.exit(0)


try:
    import numpy as np
except Exception as e:  # noqa: BLE001
    done("numpy", "NumPy is not installed for this Python (%s): the harness needs it, as BRAIN's alphas do." % e)
out["numpy"] = np.__version__
np.seterr(all="ignore")

with open(os.path.join(HERE, "alpha_cell.py"), encoding="utf-8") as f:
    src = f.read()
try:
    code = compile(src, "alpha_cell.py", "exec")
except SyntaxError as e:
    done("syntax", "Not valid Python: %s" % e.msg, None, e.lineno)


def cell_line(tb):
    line = None
    for frame in traceback.extract_tb(tb):
        if frame.filename == "alpha_cell.py":
            line = frame.lineno
    return line


import brain.alphas as ba  # noqa: E402

ns = {"__name__": "alpha_cell", "np": np}
try:
    exec(code, ns)
except Exception as e:  # noqa: BLE001
    done("exception", "The cell failed before the alpha ran: %s: %s" % (type(e).__name__, e), None, cell_line(sys.exc_info()[2]))
if len(ba.registered) != 1:
    done("exception", "%d functions are decorated with @alpha; BRAIN runs exactly one." % len(ba.registered))
fn = ba.registered[0]

rng = np.random.default_rng(7)
days, lookback, n0 = int(opts["days"]), max(1, int(opts["lookback"])), max(2, int(opts["instruments"]))
n1 = n0 + max(1, n0 // 5)
grow_at = days // 2
# The fields the decorator declares (else the ones the checks saw it read).
fields = (ba.declared[0]["data"] if ba.declared and ba.declared[0]["data"] else opts["fields"]) or ["close"]
GROUPS = {"market", "sector", "industry", "subindustry", "exchange", "country", "currency"}
base = {}
for k, name in enumerate(fields):
    if name == "universe":
        continue
    if name in GROUPS:
        # Group labels: a few groups, the same for an instrument every day.
        labels = rng.integers(0, 4 if name in ("market", "exchange", "country", "currency") else 11, size=n1)
        base[name] = np.tile(labels, (days + lookback, 1)).astype(np.float32)
        continue
    walk = np.cumsum(rng.normal(0, 0.02, size=(days + lookback, n1)), axis=0)
    level = 50.0 * np.exp(walk) * (1 + k)
    level[rng.random(size=level.shape) < 0.02] = np.nan
    base[name] = level.astype(np.float32)
# Today's universe: most instruments in, a few out on any day.
base["universe"] = (rng.random(size=(days + lookback, n1)) > 0.05).astype(np.float32)


class Data:
    def __init__(self, arrays):
        object.__setattr__(self, "_arrays", arrays)

    def __getattr__(self, name):
        arrays = object.__getattribute__(self, "_arrays")
        if name in arrays:
            return arrays[name]
        raise AttributeError("no field %r here (the harness makes the fields the alpha reads)" % name)

    def __getitem__(self, name):
        return self.__getattr__(name)

    def __setattr__(self, name, value):
        raise AttributeError("data is read-only")


class Store:
    def __init__(self):
        object.__setattr__(self, "_defaults", {})
        object.__setattr__(self, "_n", n0)

    def extend(self, **values):
        defaults = object.__getattribute__(self, "_defaults")
        for k, v in values.items():
            if not isinstance(v, np.generic):
                raise TypeError("store.extend values must be NumPy scalars such as np.float32(0); %s is a %s" % (k, type(v).__name__))
            defaults[k] = v

    def _grow(self, n):
        defaults = object.__getattribute__(self, "_defaults")
        old = object.__getattribute__(self, "_n")
        for k, v in list(self.__dict__.items()):
            if isinstance(v, np.ndarray) and v.ndim >= 1 and v.shape[0] == old:
                if k not in defaults:
                    raise TypeError("store.%s holds one value per instrument but has no store.extend default: it cannot grow with the universe" % k)
                pad = np.full((n - old,) + v.shape[1:], defaults[k], dtype=v.dtype)
                object.__setattr__(self, k, np.concatenate([v, pad]))
        object.__setattr__(self, "_n", n)


store = Store()
# What the decorator declares: names start empty; a typed entry ({"name", "dims", "extend"})
# grows with the universe, filled with its `extend` value, which must be a NumPy scalar.
for decl in (ba.declared[0]["store"] if ba.declared else []):
    if isinstance(decl, dict):
        name = decl.get("name")
        if not isinstance(name, str):
            done("extend", "A store declaration needs a name: %r" % (decl,))
        ext = decl.get("extend")
        if ext is not None:
            if not isinstance(ext, np.generic):
                done("extend", "store entry %s: its extend value must be a NumPy scalar such as np.float64(np.nan), not %s" % (name, type(ext).__name__))
            object.__getattribute__(store, "_defaults")[name] = ext
        object.__setattr__(store, name, None)
    elif isinstance(decl, str):
        object.__setattr__(store, decl, None)
    else:
        done("extend", "A store declaration is a name or a dict, not %s" % type(decl).__name__)
times = []
last = None
for day in range(days):
    n = n0 if day < grow_at else n1
    if day == grow_at:
        try:
            store._grow(n1)
        except TypeError as e:
            done("extend", str(e), day)
    # BRAIN fills the lookback with history from before the first day: every day sees it all.
    rows = lookback
    end = lookback + day
    arrays = {}
    for name, full in base.items():
        a = np.array(full[end - rows: end, :n])
        a.setflags(write=False)
        arrays[name] = a
    start = time.perf_counter()
    try:
        v = fn(Data(arrays), store)
    except ValueError as e:
        line = cell_line(sys.exc_info()[2])
        if "read-only" in str(e):
            done("readonly", "A data array is read-only and the alpha changed it: copy it first (x = data.FIELD.copy()).", day, line)
        done("exception", "%s: %s" % (type(e).__name__, e), day, line)
    except IndexError as e:
        line = cell_line(sys.exc_info()[2])
        if "out of bounds" in str(e):
            done("warmup", "IndexError: the alpha looks back further than the lookback of %d day(s) gives it (%s): raise the lookback, or look back less." % (rows, e), day, line)
        done("exception", "IndexError: %s" % e, day, line)
    except TypeError as e:
        line = cell_line(sys.exc_info()[2])
        if "extend" in str(e):
            done("extend", str(e), day, line)
        done("exception", "TypeError: %s" % e, day, line)
    except Exception as e:  # noqa: BLE001
        done("exception", "%s: %s" % (type(e).__name__, e), day, cell_line(sys.exc_info()[2]))
    times.append((time.perf_counter() - start) * 1000.0)
    if not isinstance(v, np.ndarray):
        done("type", "The alpha returned a %s; BRAIN needs a NumPy array, one float32 per instrument." % type(v).__name__, day)
    if v.dtype != np.float32:
        done("dtype", "Alpha vector is not float32 (it is %s): return x.astype(np.float32)." % v.dtype, day)
    if v.shape != (n,):
        done("shape", "The vector has shape %s; BRAIN needs (%d,), one value per instrument today." % (v.shape, n), day)
    out["daysRun"] = day + 1
    last = v

if times:
    out["meanMs"] = sum(times) / len(times)
    out["maxMs"] = max(times)
if last is not None:
    nan = float(np.isnan(last).mean())
    out["nanShare"] = nan
    if nan == 1.0:
        out["warnings"].append("The last vector is all NaN: BRAIN would hold no positions that day.")
    elif np.nanstd(last) == 0:
        out["warnings"].append("The last vector is constant: after neutralization it holds nothing.")
done()
"#;

/// The Python to run: the one asked for, `PITWALL_PYTHON`, or the first of `python3`, `python`.
pub fn find_python(asked: &str) -> Option<String> {
    let mut tries: Vec<String> = Vec::new();
    if !asked.trim().is_empty() {
        tries.push(asked.trim().to_string());
    }
    if let Ok(p) = std::env::var("PITWALL_PYTHON")
        && !p.trim().is_empty()
    {
        tries.push(p);
    }
    tries.extend(["python3".to_string(), "python".to_string()]);
    tries.into_iter().find(|p| {
        Command::new(p)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

/// Pitwall's own Python environment, under its data folder: made by [`setup`], with NumPy in it,
/// so nothing has to be installed into the system's Python.
pub fn own_python(home: &std::path::Path) -> std::path::PathBuf {
    let env = home.join("python");
    if cfg!(windows) {
        env.join("Scripts").join("python.exe")
    } else {
        env.join("bin").join("python")
    }
}

/// What [`setup`] made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PythonSetup {
    /// The environment's Python.
    pub python: String,
    pub python_version: String,
    pub numpy: String,
}

/// Makes Pitwall's own Python environment (`<home>/python`) from the system's Python and installs
/// NumPy into it (pip, from PyPI). Needs Python 3 on the machine; NumPy itself need not be there.
/// Running it again only updates NumPy.
pub fn setup(home: &std::path::Path) -> Result<PythonSetup, String> {
    let python = own_python(home);
    if !python.exists() {
        let base = find_python("").ok_or_else(|| {
            "No Python 3 found to make Pitwall's environment from. Install it first (Arch-based: \
             sudo pacman -S python; Fedora: sudo dnf install python3; Debian or Ubuntu: sudo apt install python3 python3-venv; Windows: \
             winget install Python.Python.3.12; macOS: brew install python), then try again."
                .to_string()
        })?;
        let made = Command::new(&base)
            .args(["-m", "venv"])
            .arg(home.join("python"))
            .output()
            .map_err(|e| format!("could not run {base}: {e}"))?;
        if !made.status.success() {
            return Err(format!(
                "{base} could not make an environment ({}). On Debian or Ubuntu install python3-venv.",
                String::from_utf8_lossy(&made.stderr).trim()
            ));
        }
    }
    let installed = Command::new(&python)
        .args([
            "-m",
            "pip",
            "install",
            "--upgrade",
            "--disable-pip-version-check",
            "numpy",
        ])
        .output()
        .map_err(|e| format!("could not run pip: {e}"))?;
    if !installed.status.success() {
        let why = String::from_utf8_lossy(&installed.stderr);
        let last = why
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        return Err(format!("pip could not install NumPy: {last}"));
    }
    let probe = Command::new(&python)
        .args([
            "-I",
            "-c",
            "import sys, numpy; print(sys.version.split()[0], numpy.__version__)",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&probe.stdout);
    let mut parts = text.split_whitespace();
    match (parts.next(), parts.next()) {
        (Some(v), Some(n)) if probe.status.success() => Ok(PythonSetup {
            python: python.display().to_string(),
            python_version: v.to_string(),
            numpy: n.to_string(),
        }),
        _ => Err(format!(
            "NumPy did not load after installing: {}",
            String::from_utf8_lossy(&probe.stderr).trim()
        )),
    }
}

/// Runs `source` (a Python alpha cell) on synthetic data for the `fields` it reads.
pub fn run(source: &str, fields: &[String], options: &HarnessOptions) -> HarnessReport {
    let Some(python) = find_python(&options.python) else {
        return HarnessReport::failed(
            "python",
            "No Python found (python3 or python, or set PITWALL_PYTHON): the static checks still ran.",
        );
    };
    let dir = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => return HarnessReport::failed("python", format!("no folder to run in: {e}")),
    };
    let root = dir.path();
    let write = |rel: &str, text: &str| -> std::io::Result<()> {
        let p: PathBuf = root.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::File::create(p)?.write_all(text.as_bytes())
    };
    if let Err(e) = write("brain/__init__.py", BRAIN_INIT)
        .and_then(|_| write("brain/alphas.py", BRAIN_ALPHAS))
        .and_then(|_| write("pitwall_harness.py", DRIVER))
        .and_then(|_| write("alpha_cell.py", source))
    {
        return HarnessReport::failed("python", format!("could not write the harness: {e}"));
    }
    let args = serde_json::json!({
        "days": options.days.clamp(2, 2_000),
        "lookback": options.lookback.clamp(1, 1_000),
        "instruments": options.instruments.clamp(2, 5_000),
        "fields": fields,
    });
    let child = Command::new(&python)
        .arg("-I")
        .arg(root.join("pitwall_harness.py"))
        .arg(args.to_string())
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return HarnessReport::failed("python", format!("{python} would not start: {e}")),
    };
    let deadline = Instant::now() + Duration::from_secs(options.timeout_secs.clamp(1, 600));
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return HarnessReport::failed(
                    "timeout",
                    format!(
                        "The alpha took longer than {} s over {} days: BRAIN's limits are tighter.",
                        options.timeout_secs, options.days
                    ),
                );
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return HarnessReport::failed("python", e.to_string()),
        }
    }
    let output = match child.wait_with_output() {
        Ok(o) => o,
        Err(e) => return HarnessReport::failed("python", e.to_string()),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    match stdout
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("PITWALL-HARNESS "))
        .and_then(|j| serde_json::from_str::<HarnessReport>(j).ok())
    {
        Some(r) => r,
        None => {
            let err = String::from_utf8_lossy(&output.stderr);
            HarnessReport::failed(
                "exception",
                format!(
                    "The harness ended without a report: {}",
                    err.lines().last().unwrap_or("no output")
                ),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "from brain.alphas import alpha\nimport numpy as np\n\n\n@alpha(data=[\"close\", \"market\"], store=[\"last\"])\ndef reversal(data, store):\n    if len(data.close) < 6:\n        return np.full(data.close.shape[1], np.nan, dtype=np.float32)\n    g = data.market[-1] if data.market.ndim == 2 else data.market\n    x = -(data.close[-1] / data.close[-6] - 1) + 0 * g\n    store.extend(last=np.float32(0))\n    store.last = np.nan_to_num(x)\n    x[~data.universe[-1].astype(bool)] = np.nan\n    return x.astype(np.float32)\n";

    fn run_or_skip(src: &str) -> Option<HarnessReport> {
        let options = HarnessOptions {
            days: 30,
            lookback: 10,
            ..HarnessOptions::default()
        };
        let r = run(src, &["close".to_string()], &options);
        // Without Python and NumPy on this machine there is nothing to run.
        if r.error
            .as_ref()
            .is_some_and(|e| e.kind == "python" || e.kind == "numpy")
        {
            return None;
        }
        Some(r)
    }

    #[test]
    fn the_harness_finds_what_brain_would_fail_on() {
        let Some(good) = run_or_skip(GOOD) else { return };
        assert!(good.ok, "{good:#?}");
        assert_eq!(good.days_run, 30);
        assert!(good.numpy.is_some() && good.mean_ms.is_some());

        let kind = |src: &str| {
            run_or_skip(src)
                .and_then(|r| r.error)
                .map(|e| e.kind)
                .unwrap_or_default()
        };
        assert_eq!(
            kind(&GOOD.replace("return x.astype(np.float32)", "return x.astype(np.float64)")),
            "dtype"
        );
        assert_eq!(
            kind(&GOOD.replace("    x = -(", "    data.close[0, 0] = 1\n    x = -(")),
            "readonly"
        );
        assert_eq!(kind(&GOOD.replace("np.float32(0)", "0.0")), "extend");
        assert_eq!(
            kind(&GOOD.replace("    store.extend(last=np.float32(0))\n", "")),
            "extend",
            "store.last cannot grow without a default"
        );
        assert_eq!(kind(&GOOD.replace("data.close[-6]", "data.close[-12]")), "warmup");
        assert_eq!(
            kind(&GOOD.replace("return x.astype(np.float32)", "return x[:5].astype(np.float32)")),
            "shape"
        );
        assert_eq!(kind("def broken(:\n"), "syntax");
        let e = run_or_skip(&GOOD.replace("    x = -(", "    raise RuntimeError('boom')\n    x = -("))
            .and_then(|r| r.error)
            .unwrap();
        assert_eq!((e.kind.as_str(), e.line), ("exception", Some(10)), "{e:?}");
        // The plain decorator still works.
        let plain = GOOD.replace("@alpha(data=[\"close\", \"market\"], store=[\"last\"])", "@alpha");
        let fields = ["close".to_string(), "market".to_string()];
        let r = run(
            &plain,
            &fields,
            &HarnessOptions {
                days: 10,
                lookback: 10,
                ..HarnessOptions::default()
            },
        );
        assert!(
            r.ok || r
                .error
                .as_ref()
                .is_some_and(|e| e.kind == "python" || e.kind == "numpy"),
            "{r:?}"
        );
    }
}

#[cfg(test)]
mod setup_tests {
    use super::*;

    /// Makes a real environment and installs NumPy from PyPI: needs Python 3 and the network.
    #[test]
    #[ignore = "installs NumPy from PyPI; run with --ignored"]
    fn setup_makes_an_environment_with_numpy_and_the_harness_uses_it() {
        let home = tempfile::tempdir().unwrap();
        let made = setup(home.path()).unwrap();
        assert!(own_python(home.path()).exists());
        assert!(!made.numpy.is_empty());
        let again = setup(home.path()).unwrap();
        assert_eq!(again.python, made.python);
        let source = "from brain.alphas import alpha\nimport numpy as np\nimport numpy.typing as npt\n\n\n@alpha(data=[\"close\"], store=[])\ndef reversal(data, store) -> npt.NDArray[np.float32]:\n    v = -data.close[-1].copy()\n    v[~data.universe[-1].astype(bool)] = np.nan\n    return v.astype(np.float32)\n";
        let report = run(
            source,
            &["close".to_string()],
            &HarnessOptions {
                python: made.python.clone(),
                ..HarnessOptions::default()
            },
        );
        assert!(report.ok, "{report:?}");
        assert_eq!(report.numpy.as_deref(), Some(made.numpy.as_str()));
    }
}
