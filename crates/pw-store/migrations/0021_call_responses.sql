-- What came back, for the API log: BRAIN's message for an error (or "still processing"), and the
-- start of each AI answer, or why the request failed.
ALTER TABLE api_call_log ADD COLUMN detail TEXT;
ALTER TABLE ai_call_log ADD COLUMN response_preview TEXT;
ALTER TABLE ai_call_log ADD COLUMN ok INTEGER NOT NULL DEFAULT 1;
CREATE INDEX ai_call_log_by_provider ON ai_call_log (provider, ts);
