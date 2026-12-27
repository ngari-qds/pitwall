CREATE TABLE spc_prompt_run (
    run_id TEXT PRIMARY KEY,
    prompt_id TEXT NOT NULL REFERENCES spc_prompt(id) ON DELETE CASCADE,
    prompt_text TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    provider TEXT,
    model_version TEXT,
    searched INTEGER,
    searches INTEGER,
    output_json TEXT NOT NULL,
    problems_json TEXT NOT NULL
);
CREATE INDEX spc_prompt_run_by_prompt ON spc_prompt_run(prompt_id, created_at DESC);
