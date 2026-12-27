use pw_store::Store;
use pw_store::catalog::{DatasetRow, FieldRow, FieldSet, ScopeKey};
use pw_store::spc_prompts::{SpcPromptDraft, SpcRunOrigin};
use serde_json::json;

#[test]
fn brain_underutilized_labels_are_kept_only_for_the_exact_catalog_scope() {
    let store = Store::open_in_memory().unwrap();
    let exact = ScopeKey::new("EQUITY", "AMR", 1, "TOP600");
    let shared = ScopeKey::new("EQUITY", "AMR", 1, "TOP300");
    let tagged = DatasetRow::from_brain(&json!({"id": "news", "underutilized": true})).unwrap();
    let untagged = DatasetRow::from_brain(&json!({"id": "news", "underutilized": false})).unwrap();
    let field = FieldRow::from_brain(&json!({
        "id": "headlines", "dataset": {"id": "news"}, "type": "VECTOR", "underutilized": true
    })).unwrap();
    store.upsert_datasets(&exact, &[tagged]).unwrap();
    store.upsert_datasets(&shared, &[untagged]).unwrap();
    store.upsert_fields(&exact, &[field]).unwrap();
    store.share_fields("news", &exact, std::slice::from_ref(&shared)).unwrap();

    let original = &store.field_pool(&exact).unwrap()[0];
    assert_eq!((original.underutilized, original.dataset_underutilized), (Some(true), Some(true)));
    let inferred = &store.field_pool(&shared).unwrap()[0];
    assert_eq!((inferred.underutilized, inferred.dataset_underutilized), (None, Some(false)));
    assert_eq!(store.datasets_overview().unwrap()[0].underutilized_regions, ["AMR"]);
    assert_eq!(store.dataset_page("news").unwrap().fields[0].underutilized_scopes, [exact.label()]);
}

#[test]
fn field_matrix_applies_coverage_to_each_exact_scope_and_keeps_named_sets() {
    let store = Store::open_in_memory().unwrap();
    let large = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let small = ScopeKey::new("EQUITY", "USA", 1, "TOP500");
    let field = |id: &str, coverage| FieldRow {
        underutilized: None,
        id: id.into(),
        dataset_id: None,
        kind: "MATRIX".into(),
        description: Some("Issuer cash flow".into()),
        coverage,
        date_coverage: Some(0.8),
        user_count: None,
        alpha_count: None,
    };
    store.upsert_fields(&large, &[field("cash_a", Some(0.9)), field("cash_b", None)]).unwrap();
    store.upsert_fields(&small, &[field("cash_a", Some(0.3)), field("cash_c", Some(0.8))]).unwrap();
    let scopes = [large, small];
    let exact = store.field_matrix(&scopes, 2, "", 0.0, 0).unwrap();
    assert_eq!(exact.total, 1);
    assert_eq!(exact.rows[0].id, "cash_a");
    assert!(exact.rows[0].markets.iter().all(Option::is_some));
    assert_eq!(store.field_matrix(&scopes, 2, "", 0.5, 0).unwrap().total, 0);
    let filtered = store.field_matrix(&scopes, 1, "Issuer cash", 0.5, 0).unwrap();
    assert_eq!(filtered.total, 2);
    assert!(filtered.rows[0].markets[1].is_none());
    assert_eq!(filtered.rows[1].markets[1].as_ref().unwrap().date_coverage, Some(0.8));
    let set = FieldSet { name: String::new(), scopes: scopes.to_vec(), fields: vec!["cash_a".into(), "cash_a".into()] };
    store.edit_field_set("Cash research", Some(set)).unwrap();
    assert_eq!(store.field_sets().unwrap()[0].fields, ["cash_a"]);
    assert!(store.edit_field_set("cash research", None).unwrap().is_empty());
}

#[test]
fn spc_history_preserves_model_provenance_and_rejects_stale_samples() {
    let store = Store::open_in_memory().unwrap();
    let mut draft = SpcPromptDraft { name: "Revenue revision".into(), prompt_text: "Review a short list of current revenue forecasts.".into(), ..Default::default() };
    let prompt = store.save_spc_prompt(&draft).unwrap();
    let origin = || SpcRunOrigin { prompt_text: &prompt.prompt_text, provider: Some("local"), searched: Some(false), searches: Some(0) };
    store.record_spc_output_for(&prompt.id, "[]", &["empty output".into()], Some("Phi"), Some("phi3.5:3.8b"), &[], Some(origin())).unwrap();
    let history = store.spc_run_history(&prompt.id).unwrap();
    assert_eq!((history[0].searched, history[0].searches), (Some(false), Some(0)));
    assert!(history[0].current_prompt);
    draft.id = Some(prompt.id.clone());
    draft.prompt_text = "Review the current quarter's changes in revenue guidance.".into();
    store.save_spc_prompt(&draft).unwrap();
    assert!(!store.spc_run_history(&prompt.id).unwrap()[0].current_prompt);
    assert!(store.record_spc_output_for(&prompt.id, "[]", &[], None, None, &[], Some(origin())).is_err());
    assert!(store.spc_prompt(&prompt.id).unwrap().output_json.is_none());
    assert_eq!(store.spc_run_history(&prompt.id).unwrap().len(), 1);
}
