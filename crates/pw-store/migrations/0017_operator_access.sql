-- Schema v17: which operators this account can use. BRAIN lists operators open to every account
-- (level ALL) beside ones only some accounts have (by their level or role). An operator that is not
-- open to everyone is used once the account has shown it can: one of its alphas uses it, or a
-- simulation with it succeeded, or you turned it on. BRAIN refusing it turns it off.
ALTER TABLE operator ADD COLUMN access_choice TEXT CHECK (access_choice IN ('on', 'off'));
ALTER TABLE operator ADD COLUMN access_confirmed_at INTEGER;
ALTER TABLE operator ADD COLUMN access_denied_at INTEGER;
ALTER TABLE operator ADD COLUMN access_note TEXT;
