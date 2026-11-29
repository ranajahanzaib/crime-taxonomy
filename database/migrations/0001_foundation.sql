CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE TABLE IF NOT EXISTS schema_migrations (
  version text PRIMARY KEY,
  applied_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE classification_systems (
  id text PRIMARY KEY,
  name text NOT NULL,
  authority text NOT NULL,
  namespace_note text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE sources (
  id text PRIMARY KEY,
  title text NOT NULL,
  publisher text NOT NULL,
  source_url text NOT NULL,
  dataset_id text,
  authority_level text NOT NULL,
  notes text NOT NULL DEFAULT ''
);

CREATE TABLE taxonomy_releases (
  id text PRIMARY KEY,
  system_id text NOT NULL REFERENCES classification_systems(id),
  label text NOT NULL,
  source_url text NOT NULL,
  retrieved_at timestamptz NOT NULL,
  source_published_at timestamptz,
  effective_from date,
  effective_to date,
  UNIQUE(system_id, label)
);

CREATE TABLE source_snapshots (
  id bigserial PRIMARY KEY,
  source_id text NOT NULL REFERENCES sources(id),
  release_id text NOT NULL REFERENCES taxonomy_releases(id),
  source_url text NOT NULL,
  file_path text NOT NULL,
  sha256 text NOT NULL CHECK (length(sha256) = 64),
  byte_count bigint NOT NULL CHECK (byte_count >= 0),
  retrieved_at timestamptz NOT NULL,
  UNIQUE(release_id, sha256)
);

CREATE TABLE classification_concepts (
  id text PRIMARY KEY,
  system_id text NOT NULL REFERENCES classification_systems(id),
  external_code text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE(system_id, external_code)
);

CREATE TABLE classification_versions (
  id bigserial PRIMARY KEY,
  concept_id text NOT NULL REFERENCES classification_concepts(id),
  release_id text NOT NULL REFERENCES taxonomy_releases(id),
  label text NOT NULL,
  description text,
  index_code text,
  active boolean,
  raw_record jsonb NOT NULL,
  search_document tsvector GENERATED ALWAYS AS (to_tsvector('english', coalesce(label,'') || ' ' || coalesce(description,''))) STORED,
  UNIQUE(concept_id, release_id)
);

CREATE TABLE classification_relationships (
  id bigserial PRIMARY KEY,
  release_id text NOT NULL REFERENCES taxonomy_releases(id),
  source_concept_id text NOT NULL REFERENCES classification_concepts(id),
  target_concept_id text NOT NULL REFERENCES classification_concepts(id),
  relationship_type text NOT NULL CHECK (relationship_type IN ('belongs_to','broader_than','narrower_than','supersedes','replaced_by')),
  source_snapshot_id bigint REFERENCES source_snapshots(id),
  UNIQUE(release_id, source_concept_id, target_concept_id, relationship_type),
  CHECK (source_concept_id <> target_concept_id)
);

CREATE TABLE crosswalk_mappings (
  id bigserial PRIMARY KEY,
  source_concept_id text NOT NULL REFERENCES classification_concepts(id),
  target_concept_id text NOT NULL REFERENCES classification_concepts(id),
  relationship_type text NOT NULL CHECK (relationship_type IN ('exact_match','close_match','related_match','observed_mapping','possible_mapping')),
  lifecycle text NOT NULL CHECK (lifecycle IN ('candidate','reviewed','accepted','rejected')) DEFAULT 'candidate',
  created_at timestamptz NOT NULL DEFAULT now(),
  CHECK (source_concept_id <> target_concept_id),
  UNIQUE(source_concept_id, target_concept_id, relationship_type)
);

CREATE TABLE mapping_evidence (
  id bigserial PRIMARY KEY,
  mapping_id bigint NOT NULL REFERENCES crosswalk_mappings(id) ON DELETE CASCADE,
  evidence_type text NOT NULL CHECK (evidence_type IN ('official_definition','official_crosswalk','observed_records','expert_review','conflicting_definition')),
  source_snapshot_id bigint REFERENCES source_snapshots(id),
  observation_count bigint,
  evidence jsonb NOT NULL DEFAULT '{}'::jsonb,
  retrieved_at timestamptz NOT NULL,
  CHECK (observation_count IS NULL OR observation_count >= 0)
);

CREATE TABLE classification_observations (
  iucr_concept_id text NOT NULL REFERENCES classification_concepts(id),
  chicago_fbi_concept_id text NOT NULL REFERENCES classification_concepts(id),
  year integer NOT NULL,
  record_count bigint NOT NULL CHECK (record_count >= 0),
  source_snapshot_id bigint NOT NULL REFERENCES source_snapshots(id),
  PRIMARY KEY(iucr_concept_id, chicago_fbi_concept_id, year, source_snapshot_id)
);

CREATE TABLE mapping_reviews (
  id bigserial PRIMARY KEY,
  mapping_id bigint NOT NULL REFERENCES crosswalk_mappings(id) ON DELETE CASCADE,
  decision text NOT NULL CHECK (decision IN ('accepted','rejected','needs_review')),
  reviewer text NOT NULL,
  rationale text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE ingestion_runs (
  id bigserial PRIMARY KEY,
  started_at timestamptz NOT NULL,
  finished_at timestamptz,
  status text NOT NULL CHECK (status IN ('running','succeeded','failed')),
  source_id text NOT NULL,
  manifest jsonb NOT NULL DEFAULT '{}'::jsonb,
  error text
);

CREATE TABLE taxonomy_changes (
  id bigserial PRIMARY KEY,
  system_id text NOT NULL REFERENCES classification_systems(id),
  from_release_id text REFERENCES taxonomy_releases(id),
  to_release_id text NOT NULL REFERENCES taxonomy_releases(id),
  concept_id text REFERENCES classification_concepts(id),
  change_type text NOT NULL CHECK (change_type IN ('added','removed','label_changed','status_changed','definition_changed')),
  before_value jsonb,
  after_value jsonb,
  detected_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE graph_layouts (
  id bigserial PRIMARY KEY,
  release_id text NOT NULL REFERENCES taxonomy_releases(id),
  layout_name text NOT NULL,
  layout_version text NOT NULL,
  coordinates jsonb NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE(release_id, layout_name, layout_version)
);

CREATE INDEX classification_versions_search_idx ON classification_versions USING gin(search_document);
CREATE INDEX classification_versions_label_trgm_idx ON classification_versions USING gin(label gin_trgm_ops);
CREATE INDEX relationships_source_idx ON classification_relationships(source_concept_id, relationship_type);
CREATE INDEX relationships_target_idx ON classification_relationships(target_concept_id, relationship_type);
CREATE INDEX observations_year_idx ON classification_observations(year);

INSERT INTO classification_systems(id,name,authority,namespace_note) VALUES
 ('chicago-iucr','Chicago Police Department IUCR','City of Chicago','Current public catalog; codes are preserved as strings.'),
 ('chicago-fbi-field','Chicago-published FBI field','Chicago Data Portal','A distinct Chicago-published field. No equivalence to FBI UCR/SRS or NIBRS is asserted.'),
 ('fbi-nibrs','FBI NIBRS','Federal Bureau of Investigation','Separate versioned NIBRS namespace; never equated to Chicago-published FBI field.'),
 ('fbi-srs','FBI UCR/SRS','Federal Bureau of Investigation','Namespace reserved; authoritative release data has not yet been loaded.')
ON CONFLICT (id) DO NOTHING;

INSERT INTO sources(id,title,publisher,source_url,dataset_id,authority_level,notes) VALUES
 ('chicago-iucr-catalog','Chicago Police Department - Illinois Uniform Crime Reporting (IUCR) Codes','City of Chicago','https://data.cityofchicago.org/resource/c7ck-438e.json','c7ck-438e','official','Current public classification catalog.'),
 ('chicago-crime-data','Chicago Crimes - 2001 to Present','City of Chicago','https://data.cityofchicago.org/resource/ijzp-q8t2.json','ijzp-q8t2','official','Used for grouped observations only; no case-level records imported.'),
 ('fbi-ucr-docs','FBI Uniform Crime Reporting program','Federal Bureau of Investigation','https://www.fbi.gov/how-we-can-help-you/more-fbi-services-and-information/ucr',NULL,'official','Registry entry only; classifications not loaded.'),
 ('fbi-nibrs-docs','FBI NIBRS User Manual 2025.0','Federal Bureau of Investigation','https://le.fbi.gov/file-repository/nibrs-user-manual-2025-0-062625.pdf',NULL,'official','Authoritative offense listing and definitions; separately versioned as NIBRS 2025.0.')
ON CONFLICT (id) DO NOTHING;

INSERT INTO schema_migrations(version) VALUES ('0001_foundation') ON CONFLICT DO NOTHING;
