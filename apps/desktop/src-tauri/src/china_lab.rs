//! Owner-only diagnostics over existing account-local China simulations.

use std::{collections::BTreeSet, sync::Arc};

use pw_brain::{Alpha, Settings, SimulationKind, Stats};
use pw_fx::Catalog;
use pw_store::{
    Store,
    alphas::{AlphaFilter, AlphaOrder, AlphaRow},
    catalog::ScopeKey,
    series::Series,
};
use serde::{Deserialize, Serialize};

use crate::core::{CmdResult, CommandError, Core};

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new("invalid", message.into())
}

fn can_access(locked: bool, configured: Option<&str>, authenticated: &str, owner_machine: bool) -> bool {
    !locked
        && owner_machine
        && configured
            .map(str::trim)
            .is_some_and(|owner| !owner.is_empty() && owner == authenticated)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Request {
    baseline: String,
    inverse: Option<String>,
    transfer: Option<String>,
    confirm_units: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    baseline: String,
    inverse: Option<String>,
    baseline_expression: String,
    inverse_expression: String,
    settings: Settings,
    fields_in_scope: usize,
    catalog_checked: bool,
    variants: Vec<Variant>,
    baseline_stats: Option<Stats>,
    inverse_stats: Option<Stats>,
    saved_inverses: Vec<SavedRun>,
    saved_transfers: Vec<SavedRun>,
    pair: Option<Pair>,
    transfer: Option<Transfer>,
    top2000u_fields: usize,
    datasets: Vec<String>,
    neutralizations: Vec<String>,
    offered_universes: Vec<String>,
    proxy_expression: Option<String>,
    notes: Vec<String>,
}

#[derive(Serialize)]
struct Variant {
    method: &'static str,
    expression: String,
    family: &'static str,
    settings: Option<Settings>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BrowseRequest {
    search: String,
    delay: Option<i64>,
    universe: Option<String>,
    order: AlphaOrder,
    offset: u32,
}

#[derive(Serialize)]
pub(crate) struct BrowsePage {
    rows: Vec<AlphaRow>,
    more: bool,
}

#[derive(Serialize)]
struct SavedRun {
    id: String,
    sharpe: Option<f64>,
    fitness: Option<f64>,
}

fn browse(store: &Store, request: BrowseRequest) -> CmdResult<BrowsePage> {
    let search = request.search.trim();
    let mut rows = store.alphas(&AlphaFilter {
        region: Some("CHN".into()),
        fast_equity_only: true,
        search: (!search.is_empty()).then(|| search.chars().take(160).collect()),
        delay: request.delay,
        universe: request.universe,
        order: request.order,
        offset: Some(request.offset),
        limit: Some(25),
        ..Default::default()
    })?;
    let more = rows.len() == 25;
    rows.truncate(24);
    Ok(BrowsePage { rows, more })
}

fn saved_matches(
    store: &Store,
    baseline: &str,
    code: &str,
    settings_match: impl Fn(&Settings) -> bool,
) -> CmdResult<Vec<SavedRun>> {
    let Some(identity) = pw_fx::canonical(code) else {
        return Ok(Vec::new());
    };
    let mut matches = Vec::new();
    for id in store
        .alphas_with_canonical_hash(&identity.hash)?
        .into_iter()
        .rev()
    {
        if id == baseline {
            continue;
        }
        let alpha = store.alpha(&id)?;
        if expression(&alpha)
            .is_ok_and(|(actual, settings)| settings_match(settings) && inverse_matches(code, actual))
        {
            matches.push(SavedRun {
                id,
                sharpe: alpha.in_sample.as_ref().and_then(|stats| stats.sharpe),
                fitness: alpha.in_sample.as_ref().and_then(|stats| stats.fitness),
            });
        }
        if matches.len() == 12 {
            break;
        }
    }
    Ok(matches)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Transfer {
    id: String,
    stats: Option<Stats>,
    days: usize,
    start: Option<i32>,
    end: Option<i32>,
    original_pnl: Option<f64>,
    transfer_pnl: Option<f64>,
}

fn direct_pair(store: &Store, baseline: &str, candidate: &str) -> CmdResult<Option<Pair>> {
    let a = store.series_with_source(baseline, pw_sync::pnl::PNL)?;
    let b = store.series_with_source(candidate, pw_sync::pnl::PNL)?;
    Ok(match (a, b) {
        (Some((a, source_a)), Some((b, source_b))) if source_a == "daily-pnl" && source_b == "daily-pnl" => {
            let pair = align(&a, &b);
            (pair.days.len() >= 2).then_some(pair)
        }
        _ => None,
    })
}

fn transfer_check(base: &Settings, other: &Settings) -> CmdResult<()> {
    if !matches!(base.universe.as_str(), "TOP2000" | "TOP3000") {
        return Err(invalid(
            "The universe transfer control starts with TOP2000 or TOP3000.",
        ));
    }
    let mut expected = base.clone();
    expected.universe = "TOP2000U".into();
    if &expected != other {
        return Err(invalid(
            "The transfer run must use TOP2000U and preserve every other saved setting, including delay.",
        ));
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Pair {
    days: Vec<i32>,
    baseline: Vec<f64>,
    inverse: Vec<f64>,
    symmetric: Vec<f64>,
    antisymmetric: Vec<f64>,
    baseline_only_days: usize,
    inverse_only_days: usize,
}

fn align(baseline: &Series, inverse: &Series) -> Pair {
    let mut pair = Pair {
        days: Vec::new(),
        baseline: Vec::new(),
        inverse: Vec::new(),
        symmetric: Vec::new(),
        antisymmetric: Vec::new(),
        baseline_only_days: baseline.len(),
        inverse_only_days: inverse.len(),
    };
    let mut a = baseline.days.iter().zip(&baseline.values).peekable();
    let mut b = inverse.days.iter().zip(&inverse.values).peekable();
    while let (Some(&(day_a, pnl_a)), Some(&(day_b, pnl_b))) = (a.peek(), b.peek()) {
        match day_a.cmp(day_b) {
            std::cmp::Ordering::Less => {
                a.next();
            }
            std::cmp::Ordering::Greater => {
                b.next();
            }
            std::cmp::Ordering::Equal => {
                pair.days.push(*day_a);
                pair.baseline.push(*pnl_a);
                pair.inverse.push(*pnl_b);
                pair.symmetric.push(pnl_a * 0.5 + pnl_b * 0.5);
                pair.antisymmetric.push(pnl_a * 0.5 - pnl_b * 0.5);
                pair.baseline_only_days -= 1;
                pair.inverse_only_days -= 1;
                a.next();
                b.next();
            }
        }
    }
    pair
}

fn expression(alpha: &Alpha) -> CmdResult<(&str, &Settings)> {
    let settings = alpha
        .settings
        .as_ref()
        .ok_or_else(|| invalid("This alpha has no saved settings."))?;
    if !settings.region.eq_ignore_ascii_case("CHN")
        || !settings.instrument_type.eq_ignore_ascii_case("EQUITY")
        || !settings.language.eq_ignore_ascii_case("FASTEXPR")
        || alpha.kind != Some(SimulationKind::Regular)
    {
        return Err(invalid(
            "Choose a regular CHN equity alpha written in Fast Expression.",
        ));
    }
    let code = alpha
        .regular
        .as_ref()
        .and_then(|record| record.code.as_deref())
        .filter(|code| !code.trim().is_empty())
        .ok_or_else(|| invalid("This alpha has no saved expression."))?;
    Ok((code, settings))
}

fn inverse_matches(expected: &str, actual: &str) -> bool {
    pw_fx::canonical(expected)
        .zip(pw_fx::canonical(actual))
        .is_some_and(|(a, b)| a.hash == b.hash)
}

fn check_inverse(expected: &str, base: &Settings, actual: &str, other: &Settings) -> CmdResult<()> {
    if base != other {
        let a = serde_json::to_value(base).map_err(|error| invalid(error.to_string()))?;
        let b = serde_json::to_value(other).map_err(|error| invalid(error.to_string()))?;
        let keys: BTreeSet<_> = a
            .as_object()
            .into_iter()
            .chain(b.as_object())
            .flat_map(|map| map.keys())
            .collect();
        let differences: Vec<_> = keys
            .into_iter()
            .filter(|key| a.get(*key) != b.get(*key))
            .map(String::as_str)
            .collect();
        return Err(invalid(format!(
            "Saved simulation settings differ: {}.",
            differences.join(", ")
        )));
    }
    if !inverse_matches(expected, actual) {
        return Err(invalid(
            "The inverse run must match the generated sign inversion of the original final expression.",
        ));
    }
    Ok(())
}

fn inspect(store: &Store, request: Request) -> CmdResult<Report> {
    let baseline_id = request.baseline.trim();
    let baseline = store.alpha(baseline_id)?;
    let (source, settings) = expression(&baseline)?;
    let expected = pw_auto::judge::with_last(source, |last| Some(format!("-({last})")))
        .ok_or_else(|| invalid("Could not identify the final expression to invert."))?;
    let scope = ScopeKey::new(
        &settings.instrument_type,
        &settings.region,
        settings.delay,
        &settings.universe,
    );
    let records = store.fields_in_scope(&scope)?;
    let scope_fields: BTreeSet<_> = records.iter().map(|(id, _, _)| id.clone()).collect();
    let datasets: BTreeSet<_> = records
        .into_iter()
        .filter_map(|(_, _, dataset)| dataset)
        .collect();
    let fields_in_scope = scope_fields.len();
    let access = store.access()?.into_iter().find(|row| {
        row.region == "CHN" && row.delay == settings.delay && row.instrument_type == settings.instrument_type
    });
    let top2000u_fields = store
        .fields_in_scope(&ScopeKey::new(
            &settings.instrument_type,
            "CHN",
            settings.delay,
            "TOP2000U",
        ))?
        .len();
    let mut variants = Vec::new();
    let mut catalog_checked = false;
    let mut proxy_expression = None;
    if fields_in_scope > 0
        && let Some(catalog) = pw_auto::catalog::read_only_compiler_catalog(store)?
    {
        let scoped = pw_auto::catalog::ScopedCatalog::new(store, &catalog, settings)?;
        catalog_checked = scoped.knows_operators();
        if catalog_checked {
            let mut seen = BTreeSet::new();
            if let Some(original) = pw_fx::canonical(source) {
                seen.insert(original.hash);
            }
            for (method, template) in [
                ("Rank the existing signal", "rank({x})"),
                ("Use the five-day change", "ts_delta({x}, 5)"),
                ("Center on its own 20-day history", "ts_zscore({x}, 20)"),
                ("Slow the existing signal", "ts_mean({x}, 5)"),
                ("Hold changes below a turnover threshold", "hump({x}, hump=0.01)"),
                (
                    "Remove half the industry mean",
                    "0.5 * {x} + 0.5 * group_neutralize({x}, industry)",
                ),
                ("Compare with subindustry peers", "group_rank({x}, subindustry)"),
                ("Winsorize outliers before ranking", "rank(winsorize({x}, std=3))"),
                ("Compare fast and slow signal", "ts_mean({x}, 5) - ts_mean({x}, 20)"),
                ("Require a sustained signal", "ts_median({x}, 10)"),
                ("Rank within liquidity bands", "group_rank({x}, densify(bucket(rank(adv20), range=\"0,1,0.25\")))"),
                ("Discount elevated prior volatility", "rank({x}) * (1 - rank(ts_delay(ts_std_dev(returns, 20), 1)))"),
                (
                    "Prior session range conditioning",
                    "rank({x}) * (1 - rank(ts_delay((high - low) / close, 1)))",
                ),
                (
                    "Prior volume participation",
                    "rank({x}) * rank(ts_delay(if_else(adv20 > 0, volume / adv20, nan), 1))",
                ),
                (
                    "Reduce capitalization exposure",
                    "group_neutralize(rank({x}), densify(bucket(rank(cap), range=\"0,1,0.2\")))",
                ),
            ] {
                if let Some(expression) = pw_auto::judge::with_last(source, |last| {
                    Some(template.replace("{x}", &format!("({last})")))
                }) {
                    let check = pw_fx::check(&expression, &scoped, &Default::default());
                    if check.fit_to_draft()
                        && check.analysis.as_ref().is_some_and(|analysis| {
                            analysis.fields.iter().all(|field| {
                                field.kind == pw_fx::FieldKind::Group || scope_fields.contains(&field.name)
                            })
                        })
                        && check
                            .canonical
                            .is_some_and(|canonical| seen.insert(canonical.hash))
                    {
                        variants.push(Variant {
                            method,
                            expression,
                            family: "Signal treatments",
                            settings: None,
                        });
                    }
                }
            }
            for (method, expression) in [
                (
                    "Prior overnight gap control",
                    "rank(ts_delay(open / ts_delay(close, 1) - 1, 1))",
                ),
                (
                    "Prior intraday return control",
                    "rank(ts_delay(close / open - 1, 1))",
                ),
            ] {
                let check = pw_fx::check(expression, &scoped, &Default::default());
                if check.fit_to_draft()
                    && check
                        .analysis
                        .as_ref()
                        .is_some_and(|a| a.fields.iter().all(|f| scope_fields.contains(&f.name)))
                    && check.canonical.is_some_and(|c| seen.insert(c.hash))
                {
                    variants.push(Variant {
                        method,
                        expression: expression.into(),
                        family: "Market controls",
                        settings: None,
                    });
                }
            }
            let proxy = "r = rank(cap); (r > 0.1 && r < 0.6) ? cap : 0";
            if settings.delay == 0
                && matches!(settings.universe.as_str(), "TOP2000" | "TOP2000U")
                && scope_fields.contains("cap")
                && pw_fx::check(proxy, &scoped, &Default::default()).fit_to_draft()
            {
                proxy_expression = Some(proxy.to_owned());
                if pw_fx::canonical(proxy).is_some_and(|identity| seen.insert(identity.hash)) {
                    variants.push(Variant {
                        method: "Capitalization-band control",
                        expression: proxy.into(),
                        family: "Market controls",
                        settings: None,
                    });
                }
            }
        }
    }
    if catalog_checked && let Some(scope_access) = &access {
        let mut experiments = Vec::new();
        if settings.decay != 6 {
            let mut control = settings.clone();
            control.decay = 6;
            experiments.push(("Decay 6 turnover stress", control));
        }
        for (method, name) in [
            ("Industry neutralization", "INDUSTRY"),
            ("Subindustry neutralization", "SUBINDUSTRY"),
            ("Risk-handled neutralization", "SLOW_AND_FAST"),
        ] {
            if settings.neutralization != name
                && scope_access.neutralizations.iter().any(|value| value == name)
            {
                let mut control = settings.clone();
                control.neutralization = name.into();
                experiments.push((method, control));
            }
        }
        if matches!(settings.universe.as_str(), "TOP2000" | "TOP3000")
            && scope_access.universes.iter().any(|value| value == "TOP2000U")
        {
            let mut control = settings.clone();
            control.universe = "TOP2000U".into();
            experiments.push(("Transfer to TOP2000U", control));
        }
        if let Some(catalog) = pw_auto::catalog::read_only_compiler_catalog(store)? {
            for (method, control) in experiments {
                let scoped = pw_auto::catalog::ScopedCatalog::new(store, &catalog, &control)?;
                if scoped.knows_operators()
                    && pw_fx::check(source, &scoped, &Default::default()).fit_to_draft()
                {
                    variants.push(Variant {
                        method,
                        expression: source.into(),
                        family: "Settings controls",
                        settings: Some(control),
                    });
                }
            }
        }
    }
    let saved_inverses = saved_matches(store, baseline_id, &expected, |other| settings == other)?;
    let saved_transfers = if matches!(settings.universe.as_str(), "TOP2000" | "TOP3000") {
        saved_matches(store, baseline_id, source, |other| {
            transfer_check(settings, other).is_ok()
        })?
    } else {
        Vec::new()
    };
    let baseline_expression = source.to_owned();
    let settings_snapshot = settings.clone();
    let mut report = Report {
        baseline: baseline.id,
        inverse: None,
        baseline_expression,
        inverse_expression: expected,
        settings: settings_snapshot,
        fields_in_scope,
        catalog_checked,
        variants,
        baseline_stats: baseline.in_sample,
        inverse_stats: None,
        saved_inverses,
        saved_transfers,
        pair: None,
        transfer: None,
        top2000u_fields,
        datasets: datasets.into_iter().collect(),
        neutralizations: access
            .as_ref()
            .map(|row| row.neutralizations.clone())
            .unwrap_or_default(),
        offered_universes: access.map(|row| row.universes).unwrap_or_default(),
        proxy_expression,
        notes: Vec::new(),
    };
    if let Some(id) = request
        .transfer
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        let target = store.alpha(id)?;
        let (code, target_settings) = expression(&target)?;
        transfer_check(&report.settings, target_settings)?;
        if !inverse_matches(&report.baseline_expression, code) {
            return Err(invalid("The TOP2000U control must use the original expression."));
        }
        let pair = if request.confirm_units {
            direct_pair(store, baseline_id, id)?
        } else {
            None
        };
        report.transfer = Some(Transfer {
            id: target.id,
            stats: target.in_sample,
            days: pair.as_ref().map_or(0, |pair| pair.days.len()),
            start: pair.as_ref().and_then(|pair| pair.days.first().copied()),
            end: pair.as_ref().and_then(|pair| pair.days.last().copied()),
            original_pnl: pair.as_ref().map(|pair| pair.baseline.iter().sum()),
            transfer_pnl: pair.as_ref().map(|pair| pair.inverse.iter().sum()),
        });
    }
    let Some(inverse_id) = request
        .inverse
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return Ok(report);
    };
    if inverse_id == baseline_id {
        return Err(invalid("Choose a different alpha for the inverse run."));
    }
    let inverse = store.alpha(inverse_id)?;
    let (actual, settings) = expression(&inverse)?;
    check_inverse(&report.inverse_expression, &report.settings, actual, settings)?;
    report.inverse = Some(inverse.id);
    report.inverse_stats = inverse.in_sample;
    if !request.confirm_units {
        report
            .notes
            .push("Confirm compatible additive P&L units before computing symmetry.".into());
        return Ok(report);
    }
    let a = store.series_with_source(baseline_id, pw_sync::pnl::PNL)?;
    let b = store.series_with_source(inverse_id, pw_sync::pnl::PNL)?;
    match (a, b) {
        (Some((a, source_a)), Some((b, source_b))) if source_a == "daily-pnl" && source_b == "daily-pnl" => {
            let pair = align(&a, &b);
            if pair.days.len() < 2 {
                report.notes.push("There are fewer than two overlapping daily observations.".into());
            } else { report.pair = Some(pair); }
        }
        (Some(_), Some(_)) => report.notes.push("Both records must come from BRAIN's daily-pnl series. Differenced cumulative data are excluded because gaps can combine several sessions.".into()),
        _ => report.notes.push("Daily P&L is missing for one or both runs. Fetch daily P&L through the existing Alphas workflow.".into()),
    }
    Ok(report)
}

impl Core {
    pub(crate) async fn china_lab_browse(&self, request: BrowseRequest) -> CmdResult<BrowsePage> {
        let store = self.china_lab_store().await?;
        tokio::task::spawn_blocking(move || browse(&store, request))
            .await
            .map_err(|error| invalid(error.to_string()))?
    }
    pub(crate) async fn china_lab_store(&self) -> CmdResult<Arc<Store>> {
        crate::require_feature("china-lab")?;
        let denied = || {
            CommandError::new(
                "locked",
                "China Alpha Factor Lab requires the configured owner account and owner installation.",
            )
        };
        let configured = option_env!("PITWALL_CHINA_LAB_OWNER");
        if configured.is_none_or(|owner| owner.trim().is_empty()) {
            return Err(denied());
        }
        let owner_machine = self.owner_home().is_ok();
        if !owner_machine {
            return Err(denied());
        }
        let (cap, store) = self.gate().await?;
        if !can_access(false, configured, cap.user_id(), owner_machine) {
            return Err(denied());
        }
        Ok(store)
    }

    pub(crate) async fn china_lab_inspect(&self, request: Request) -> CmdResult<Report> {
        let store = self.china_lab_store().await?;
        tokio::task::spawn_blocking(move || inspect(&store, request))
            .await
            .map_err(|error| invalid(error.to_string()))?
    }

    pub(crate) async fn china_pilot_study(&self, baseline: String) -> CmdResult<serde_json::Value> {
        let store = self.china_lab_store().await?;
        tokio::task::spawn_blocking(move || {
            let mut report = inspect(&store, Request {
                baseline: baseline.clone(), inverse: None, transfer: None, confirm_units: false,
            })?;
            if let Some(inverse) = report.saved_inverses.first().map(|run| run.id.clone()) {
                report = inspect(&store, Request {
                    baseline: baseline.clone(), inverse: Some(inverse), transfer: None, confirm_units: false,
                })?;
            }
            let reliable = |stats: &Stats| pw_auto::judge::unreliable(stats).is_none();
            let measured = report.baseline_stats.as_ref().zip(report.inverse_stats.as_ref());
            let advice = match measured {
                None => serde_json::json!({"reason":"Run the matched-sign pair first. No checked inverse result is cached."}),
                Some((original, inverse)) if reliable(inverse) && inverse.sharpe.zip(original.sharpe).is_some_and(|(a,b)| a > 0.0 && a > b) =>
                    serde_json::json!({"openBaseline":report.inverse,"reason":"The measured inverse had higher Sharpe. Use its actual expression as the baseline before applying controls."}),
                Some((original, _)) if reliable(original) && original.sharpe.is_some_and(|s| s > 0.0) => {
                    let priority = if original.turnover.is_some_and(|value| value > 0.30) {
                        ["Decay 6 turnover stress", "Transfer to TOP2000U", "Risk-handled neutralization"]
                    } else {
                        ["Transfer to TOP2000U", "Risk-handled neutralization", "Decay 6 turnover stress"]
                    };
                    let method = priority.into_iter().find(|name| report.variants.iter().any(|arm| arm.method == *name));
                    serde_json::json!({"method":method,"reason":"The measured original is the stronger usable baseline. Compare a single checked control under the available CHN settings."})
                }
                _ => serde_json::json!({"reason":"The pair has no reliable positive baseline. Review the saved checks before spending another simulation."}),
            };
            Ok(serde_json::json!({"report":report,"advice":advice}))
        }).await.map_err(|error| invalid(error.to_string()))?
    }

    pub(crate) async fn china_lab_queue(
        &self,
        baseline: String,
        methods: Vec<String>,
    ) -> CmdResult<Vec<pw_auto::race::Queued>> {
        use pw_auto::race::{ManualRequest, queue_manual};
        let store = self.china_lab_store().await?;
        tokio::task::spawn_blocking(move || {
            let report = inspect(
                &store,
                Request {
                    baseline,
                    inverse: None,
                    transfer: None,
                    confirm_units: false,
                },
            )?;
            if methods.is_empty() || methods.len() > report.variants.len() + 2 {
                return Err(invalid("Select one or more of the checked research arms."));
            }
            let catalog = pw_auto::catalog::read_only_compiler_catalog(&store)?
                .ok_or_else(|| invalid("Sync the CHN scope and the operator catalog first."))?;
            if !report.catalog_checked {
                return Err(invalid("Sync the CHN scope and the operator catalog first."));
            }
            let mut selected = BTreeSet::new();
            let mut requests = Vec::new();
            for method in &methods {
                if !selected.insert(method) {
                    continue;
                }
                let (expression, settings) = match method.as_str() {
                    "original" => (report.baseline_expression.clone(), report.settings.clone()),
                    "inverse" => (report.inverse_expression.clone(), report.settings.clone()),
                    name => {
                        let arm = report
                            .variants
                            .iter()
                            .find(|arm| arm.method == name)
                            .ok_or_else(|| {
                                invalid("Reinspect the run. This treatment is no longer available.")
                            })?;
                        (
                            arm.expression.clone(),
                            arm.settings.clone().unwrap_or_else(|| report.settings.clone()),
                        )
                    }
                };
                requests.push(ManualRequest {
                    expression,
                    settings,
                    kind: SimulationKind::Regular,
                    label: Some(format!("China Lab · {}", report.baseline)),
                    hypothesis_id: None,
                    selection: None,
                    combo: None,
                });
            }
            queue_manual(&store, &catalog, &requests, false).map_err(|error| invalid(error.to_string()))
        })
        .await
        .map_err(|error| invalid(error.to_string()))?
    }

    pub(crate) async fn china_lab_trials(
        &self,
        baseline: String,
    ) -> CmdResult<Vec<pw_store::race::ManualTrial>> {
        let store = self.china_lab_store().await?;
        expression(&store.alpha(&baseline)?)?;
        Ok(store.manual_trials_for_label(Some(&format!("China Lab · {baseline}")), 100)?)
    }

    pub(crate) async fn china_lab_fetch_pnl(
        &self,
        ids: Vec<String>,
    ) -> CmdResult<pw_sync::pnl::PnlSyncReport> {
        let store = self.china_lab_store().await?;
        if ids.is_empty() || ids.len() > 5 {
            return Err(invalid("Choose one to five saved CHN alpha IDs."));
        }
        for id in &ids {
            expression(&store.alpha(id)?)?;
        }
        self.sync_pnl(Some(ids.len() as u32), ids, Vec::new()).await
    }

    pub(crate) async fn china_lab_checks(
        &self,
        alpha_id: String,
    ) -> CmdResult<Vec<pw_store::alphas::CheckRow>> {
        let store = self.china_lab_store().await?;
        let alpha = store.alpha(&alpha_id)?;
        expression(&alpha)?;
        if !alpha.in_sample.is_some_and(|stats| {
            stats.sharpe.is_some_and(|s| s > 0.0) && stats.returns.is_some_and(|r| r > 0.0)
        }) {
            return Err(invalid(
                "Run submission checks on a completed CHN alpha with positive Sharpe and return.",
            ));
        }
        self.submission_fetch(&alpha_id, "checks").await?;
        Ok(store.alpha_checks(&alpha_id)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_fails_closed_without_a_matching_account_and_owner_installation() {
        assert!(can_access(false, Some("owner"), "owner", true));
        assert!(!can_access(true, Some("owner"), "owner", true));
        assert!(!can_access(false, Some("owner"), "guest", true));
        assert!(!can_access(false, Some("owner"), "owner", false));
        assert!(!can_access(false, None, "owner", true));
    }

    #[test]
    fn components_use_only_common_dates_and_do_not_conflate_equal_costs_with_direction() {
        let a = Series::new(vec![1, 2, 4], vec![2.0, -4.0, 6.0]).unwrap();
        let b = Series::new(vec![1, 3, 4], vec![-2.0, 8.0, -6.0]).unwrap();
        let perfect = align(&a, &b);
        assert_eq!(perfect.days, [1, 4]);
        assert_eq!(perfect.symmetric, [0.0, 0.0]);
        assert_eq!(perfect.antisymmetric, [2.0, 6.0]);
        assert_eq!((perfect.baseline_only_days, perfect.inverse_only_days), (1, 1));
        let cost_a = Series::new(a.days, a.values.iter().map(|value| value - 1.0).collect()).unwrap();
        let cost_b = Series::new(b.days, b.values.iter().map(|value| value - 1.0).collect()).unwrap();
        let cost = align(&cost_a, &cost_b);
        assert_eq!(cost.symmetric, [-1.0, -1.0]);
        assert_eq!(cost.antisymmetric, perfect.antisymmetric);
    }

    #[test]
    fn rejects_changed_settings_and_non_inverse_runs() {
        let base = Settings::usa_default();
        assert!(check_inverse("-(rank(close))", &base, "- (rank(close))", &base).is_ok());
        assert!(check_inverse("-(rank(close))", &base, "rank(close)", &base).is_err());
        let mut other = base.clone();
        other.extra.insert("maxPosition".into(), serde_json::json!(true));
        assert!(check_inverse("-(rank(close))", &base, "-(rank(close))", &other).is_err());
    }

    #[test]
    fn universe_control_changes_only_the_universe() {
        let mut baseline = Settings::usa_default();
        baseline.region = "CHN".into();
        baseline.universe = "TOP2000".into();
        let mut target = baseline.clone();
        target.universe = "TOP2000U".into();
        assert!(transfer_check(&baseline, &target).is_ok());
        target.decay += 1;
        assert!(transfer_check(&baseline, &target).is_err());
    }

    #[test]
    fn browser_and_saved_matches_respect_scope_and_exact_settings() -> CmdResult<()> {
        let store = Store::open_in_memory()?;
        let mut base = Settings::usa_default();
        base.region = "CHN".into();
        base.universe = "TOP2000".into();
        let mut transfer = base.clone();
        transfer.universe = "TOP2000U".into();
        let mut changed = base.clone();
        changed.decay = 6;
        let mut overseas = base.clone();
        overseas.region = "USA".into();
        let mut python = base.clone();
        python.language = "PYTHON".into();
        let mut d0 = base.clone();
        d0.delay = 0;
        for (id, code, settings) in [
            ("base", "rank(close)", &base),
            ("inverse", "-(rank(close))", &base),
            ("transfer", "rank(close)", &transfer),
            ("decay", "-(rank(close))", &changed),
            ("usa", "-(rank(close))", &overseas),
            ("python", "-(rank(close))", &python),
            ("d0", "-(rank(close))", &d0),
        ] {
            let alpha = serde_json::from_value(serde_json::json!({
                "id": id, "type": "REGULAR", "settings": settings, "regular": { "code": code },
            }))
            .unwrap();
            let identity = pw_fx::canonical(code).unwrap();
            store.upsert_alpha(
                &alpha,
                Some(&pw_store::alphas::CodeHashes {
                    canonical_hash: identity.hash,
                    family_hash: identity.family_hash,
                }),
            )?;
        }
        let page = browse(
            &store,
            BrowseRequest {
                search: "rank(close)".into(),
                delay: Some(1),
                universe: Some("TOP2000".into()),
                order: AlphaOrder::Newest,
                offset: 0,
            },
        )?;
        assert_eq!(
            page.rows.into_iter().map(|run| run.alpha_id).collect::<Vec<_>>(),
            ["base", "decay", "inverse"]
        );
        let report = inspect(
            &store,
            Request {
                baseline: "base".into(),
                inverse: None,
                transfer: None,
                confirm_units: false,
            },
        )?;
        assert_eq!(
            report
                .saved_inverses
                .iter()
                .map(|run| run.id.as_str())
                .collect::<Vec<_>>(),
            ["inverse"]
        );
        assert_eq!(
            report
                .saved_transfers
                .iter()
                .map(|run| run.id.as_str())
                .collect::<Vec<_>>(),
            ["transfer"]
        );
        Ok(())
    }

    #[test]
    fn cached_pair_requires_unit_confirmation_and_direct_daily_series() -> CmdResult<()> {
        let store = Store::open_in_memory()?;
        let mut settings = Settings::usa_default();
        settings.region = "CHN".into();
        for (id, code) in [
            ("base", "s = rank(close); s"),
            ("inverse", "s = rank(close); -(s)"),
        ] {
            let alpha = serde_json::from_value(serde_json::json!({
                "id": id,
                "type": "REGULAR",
                "settings": &settings,
                "regular": { "code": code },
            }))
            .unwrap();
            store.upsert_alpha(&alpha, None)?;
        }
        let read = |confirm_units| {
            inspect(
                &store,
                Request {
                    baseline: "base".into(),
                    inverse: Some("inverse".into()),
                    transfer: None,
                    confirm_units,
                },
            )
        };
        assert!(read(false)?.pair.is_none());
        assert!(read(true)?.notes.iter().any(|note| note.contains("missing")));

        let a = Series::new(vec![1, 2], vec![2.0, 4.0]).unwrap();
        let b = Series::new(vec![1, 2], vec![-2.0, -4.0]).unwrap();
        let name = pw_sync::pnl::PNL;
        store.put_series("base", name, &a, "daily-pnl")?;
        store.put_series("inverse", name, &b, "pnl (differenced)")?;
        assert!(read(true)?.pair.is_none());
        store.put_series("inverse", name, &b, "daily-pnl")?;
        assert_eq!(read(true)?.pair.unwrap().symmetric, [0.0, 0.0]);
        Ok(())
    }
}
