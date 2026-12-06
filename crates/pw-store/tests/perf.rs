#![allow(clippy::unwrap_used, clippy::expect_used)]
//! A large database, the way a busy account's looks after months: thousands of alphas with daily
//! PnL, a big field catalog, thousands of tasks. The screens' reads are timed, and timed again
//! while another thread writes a long transaction (a catalog sync): a read must never wait for it.
//!
//! Slow to build the data, so it runs on request: `cargo test -p pw-store --test perf -- --ignored`.

use std::time::{Duration, Instant};

use pw_brain::Alpha;
use pw_store::Store;
use pw_store::alphas::AlphaFilter;
use pw_store::catalog::{FieldRow, ScopeKey};
use pw_store::series::Series;
use pw_store::tasks::{NewTask, TaskFilter};
use serde_json::json;

fn alpha(i: usize) -> Alpha {
    let region = ["USA", "EUR", "ASI", "CHN"][i % 4];
    serde_json::from_value(json!({
        "id": format!("A{i:06}"),
        "type": if i.is_multiple_of(10) { "SUPER" } else { "REGULAR" },
        "status": if i.is_multiple_of(3) { "ACTIVE" } else { "UNSUBMITTED" },
        "dateCreated": format!("2026-{:02}-{:02}T00:00:00Z", 1 + i % 12, 1 + i % 28),
        "settings": {"instrumentType": "EQUITY", "region": region, "universe": "TOP3000",
                     "delay": 1, "decay": 4, "neutralization": "SUBINDUSTRY", "truncation": 0.08,
                     "pasteurization": "ON", "unitHandling": "VERIFY", "nanHandling": "OFF", "language": "FASTEXPR",
                     "visualization": false},
        "regular": {"code": format!("rank(ts_delta(field_{}, {}))", i % 500, 1 + i % 60)},
        "is": {"sharpe": (i % 300) as f64 / 100.0, "fitness": 1.0, "turnover": 0.2, "returns": 0.1}
    }))
    .unwrap()
}

fn field(scope: usize, i: usize) -> FieldRow {
    FieldRow::from_brain(&json!({
        "id": format!("f{scope}_{i}_close"), "description": format!("Field {i} of dataset {}", i % 300),
        "dataset": {"id": format!("ds{}", i % 300)}, "type": if i.is_multiple_of(7) { "VECTOR" } else { "MATRIX" },
        "coverage": 0.8, "userCount": i, "alphaCount": i * 3
    }))
    .unwrap()
}

fn time<T>(what: &str, f: impl Fn() -> T) -> Duration {
    f();
    let t = Instant::now();
    for _ in 0..5 {
        f();
    }
    let d = t.elapsed() / 5;
    println!("{what:<36} {:>8.2} ms", d.as_secs_f64() * 1e3);
    d
}

#[test]
#[ignore = "builds a large database; run with --ignored"]
fn screens_stay_fast_on_a_large_database_and_while_it_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("pitwall.db")).unwrap();
    let built = Instant::now();
    let alphas: Vec<_> = (0..6_000).map(|i| (alpha(i), None)).collect();
    for chunk in alphas.chunks(500) {
        store.upsert_alphas(chunk).unwrap();
    }
    let days: Vec<i32> = (19_000..21_500).collect();
    for i in (0..6_000_i32).step_by(2) {
        let values = days.iter().map(|d| ((d + i) % 17) as f64 - 8.0).collect();
        let s = Series::new(days.clone(), values).unwrap();
        store.put_series(&format!("A{i:06}"), "pnl", &s, "perf").unwrap();
    }
    let scopes = [
        ScopeKey::new("EQUITY", "USA", 1, "TOP3000"),
        ScopeKey::new("EQUITY", "EUR", 1, "TOP2500"),
    ];
    for (k, scope) in scopes.iter().enumerate() {
        let rows: Vec<FieldRow> = (0..60_000).map(|i| field(k, i)).collect();
        store.upsert_fields(scope, &rows).unwrap();
    }
    for i in 0..3_000 {
        let id = store
            .create_task(&NewTask {
                kind: "sync".into(),
                title: format!("Task {i}"),
                params: json!({"i": i}),
                priority: 0,
                parent_id: None,
                subject_id: None,
                not_before: 0,
            })
            .unwrap();
        for j in 0..5 {
            store.log_task(&id, "info", &format!("step {j}")).unwrap();
        }
    }
    println!("built in {:.1} s", built.elapsed().as_secs_f64());

    let page = AlphaFilter {
        limit: Some(100),
        ..AlphaFilter::default()
    };
    let mut worst = Duration::ZERO;
    for d in [
        time("alpha_count", || store.alpha_count().unwrap()),
        time("alphas (one page)", || store.alphas(&page).unwrap()),
        time("alphas_matching", || store.alphas_matching(&page).unwrap()),
        time("series_coverage", || store.series_coverage("pnl").unwrap()),
        time("catalog_stats", || store.catalog_stats().unwrap()),
        time("queue_counts", || store.queue_counts().unwrap()),
        time("tasks (all)", || store.tasks(&TaskFilter::default()).unwrap()),
        time("search_fields", || {
            store.search_fields("close", Some(&scopes[0]), 50).unwrap()
        }),
        time("operators", || store.operators(true).unwrap()),
        time("meta", || store.meta("anything").unwrap()),
    ] {
        worst = worst.max(d);
    }
    assert!(worst < Duration::from_millis(250), "a screen read took {worst:?}");

    // A long write in another thread: the same reads must not wait for it.
    let store = std::sync::Arc::new(store);
    let writer = {
        let store = store.clone();
        std::thread::spawn(move || {
            let rows: Vec<FieldRow> = (0..120_000).map(|i| field(9, i)).collect();
            let t = Instant::now();
            store
                .upsert_fields(&ScopeKey::new("EQUITY", "ASI", 1, "MINVOL1M"), &rows)
                .unwrap();
            t.elapsed()
        })
    };
    std::thread::sleep(Duration::from_millis(50));
    let mut slowest = Duration::ZERO;
    let mut reads = 0;
    while !writer.is_finished() {
        let t = Instant::now();
        store.alpha_count().unwrap();
        store.alphas(&page).unwrap();
        store.queue_counts().unwrap();
        store.meta("x").unwrap();
        slowest = slowest.max(t.elapsed());
        reads += 1;
    }
    let wrote = writer.join().unwrap();
    println!(
        "write took {:.2} s; {reads} rounds of reads meanwhile, slowest {:.1} ms",
        wrote.as_secs_f64(),
        slowest.as_secs_f64() * 1e3
    );
    assert!(reads > 1, "the reads ran while the write did");
    assert!(
        slowest < wrote / 4,
        "reads waited for the write: {slowest:?} of {wrote:?}"
    );
}
