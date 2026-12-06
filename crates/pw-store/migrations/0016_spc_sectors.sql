-- Schema v16: each SPC output instrument's GICS sector (from the run, or classified for pasted
-- outputs), so sector segments are counted by company rather than by the sector a prompt targets,
-- and whether a listing check found it (listed, listed on another exchange, not found).

ALTER TABLE spc_instrument ADD COLUMN sector TEXT;
ALTER TABLE spc_instrument ADD COLUMN listing TEXT;
ALTER TABLE spc_instrument ADD COLUMN listing_detail TEXT;
