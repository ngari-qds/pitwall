-- A dataset's fields are fetched once per instrument type, region and delay and shared with the
-- other universes that list the dataset. Shared rows say where they came from (the scope label),
-- so an exact per-universe fetch can replace them and the UI can mark their figures as inferred.
ALTER TABLE datafield_availability ADD COLUMN inferred_from TEXT;
