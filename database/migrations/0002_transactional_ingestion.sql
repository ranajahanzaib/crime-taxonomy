ALTER TABLE ingestion_runs
  ADD COLUMN run_key text,
  ADD COLUMN stage text NOT NULL DEFAULT 'queued',
  ADD COLUMN checkpoint jsonb NOT NULL DEFAULT '{}'::jsonb;

CREATE UNIQUE INDEX ingestion_runs_run_key_idx
  ON ingestion_runs(run_key)
  WHERE run_key IS NOT NULL;

CREATE TABLE ingestion_quarantine (
  id bigserial PRIMARY KEY,
  run_id bigint NOT NULL REFERENCES ingestion_runs(id) ON DELETE CASCADE,
  source_file text NOT NULL,
  record_number integer NOT NULL CHECK (record_number >= 0),
  raw_record jsonb NOT NULL,
  error text NOT NULL,
  quarantined_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE(run_id, source_file, record_number, error)
);

ALTER TABLE mapping_evidence ADD COLUMN import_key text;
CREATE UNIQUE INDEX mapping_evidence_import_key_idx
  ON mapping_evidence(import_key)
  WHERE import_key IS NOT NULL;

ALTER TABLE mapping_reviews ADD COLUMN import_key text;
CREATE UNIQUE INDEX mapping_reviews_import_key_idx
  ON mapping_reviews(import_key)
  WHERE import_key IS NOT NULL;

ALTER TABLE taxonomy_changes ADD COLUMN import_key text;
CREATE UNIQUE INDEX taxonomy_changes_import_key_idx
  ON taxonomy_changes(import_key)
  WHERE import_key IS NOT NULL;

INSERT INTO schema_migrations(version) VALUES ('0002_transactional_ingestion')
ON CONFLICT DO NOTHING;
