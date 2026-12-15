# Crime Taxonomy

**An interactive atlas of crime classification systems.**

**Live demo:** [crime-taxonomy.r4na.workers.dev](https://crime-taxonomy.r4na.workers.dev)

Crime Taxonomy is a research and exploration platform that connects Chicago's Illinois Uniform Crime Reporting (IUCR) codes with federal classification systems (FBI NIBRS 2025.0). Rather than forcing artificial 1:1 crosswalks or treating co-occurrence as equivalence, the platform treats record co-occurrence as empirical evidence of an observed association, models classification namespaces separately, and quantifies classification dispersion with Shannon entropy.

![Crime Taxonomy Atlas Overview](docs/screenshots/overview.png)
_Interactive Classification Atlas with Radial layout, active hierarchy filters, and the Classification Inspector displaying empirical record counts and observed Chicago-published FBI field associations._

---

## The Problem It Solves

Criminology datasets often combine local municipal penal codes with federal reporting categories. For example, the City of Chicago publishes crime records with both a local 4-digit **IUCR code** (e.g. `0460` for `BATTERY - SIMPLE`) and an **FBI code field** (e.g. `08B`). Researchers, public interest technologists, and policy analysts frequently struggle with:

- **Namespace conflation:** Assuming local codes map one-to-one to federal definitions when definitions actually diverge.
- **Hidden ambiguity:** A single municipal code mapping to multiple federal categories over time, or multiple local offenses sharing one coarse reporting code.
- **Missing provenance:** Lack of traceable evidence for why specific mappings are asserted.
- **Unobserved categories:** Historical or rarely cited penal codes that have zero observed records in modern reporting datasets.

Crime Taxonomy maintains strict namespace isolation between local codes (`chicago-iucr`), reporting observations (`chicago-fbi-field`), and federal standards (`fbi-nibrs`), providing an evidence-driven graph and quantifiable dispersion metrics.

---

## Key Features

- **Interactive Classification Atlas:** Canvas and SVG-based graph explorer with 5 layout algorithms: Organic, Taxonomy Tree, Radial Atlas, Bipartite, and Ambiguity.
- **Deep Node Inspection:** Select any node to view official descriptions, active catalog status, index classification, observed record volumes, and source provenance.
- **Full-Text & Code Search:** Filter across 434 IUCR codes and 34 primary classification families with instant graph isolation (`⌘K`).
- **Ambiguity & Dispersion Analysis:** Calculates observed association shares, Shannon entropy $H(i) = -\sum p \log_2(p)$, missing-field coverage, year ranges (2001–2026), and dominant-code stability over time.
- **Crosswalk Matrix:** Interactive co-occurrence grid mapping 418 observed IUCR codes against 26 Chicago-published FBI code values across 8.6+ million historical records.
- **Official FBI NIBRS 2025.0 Catalog:** Complete parsed taxonomy of all 81 offense codes (71 Group A, 10 Group B) with official §2.4 definitions, crime-against categories, and conversion tracking from the FBI User Manual.
- **Side-by-Side Comparison:** Compare any two classifications to inspect description discrepancies, reporting frequencies, and annual trends.
- **High-Performance Rust Core:** Reusable `taxonomy-core` engine implementing cycle detection, transitive hierarchy traversals, and bounded graph algorithms via `petgraph`.
- **Zero-Dependency Export:** Export filtered graph subgraphs directly as standardized JSON.

---

## Showcase & Visual Walkthrough

### 1. Radial Atlas & Classification Inspector

The Radial layout organizes offenses hierarchically from core crime categories outward into specific offenses, linked by dashed lines to observed federal reporting fields.

|                    Radial Classification Atlas                     |                        Ambiguity Dispersion Layout                        |
| :----------------------------------------------------------------: | :-----------------------------------------------------------------------: |
|         ![Radial Atlas](docs/screenshots/atlas-radial.png)         |     ![Ambiguity Layout](docs/screenshots/atlas-ambiguity-layout.png)      |
| _Radial graph grouping 30 IUCR offenses under the BATTERY family._ | _Nodes clustered and colored by observed Shannon entropy and dispersion._ |

### 2. Ambiguity & Association Workspace

The Ambiguity workspace audits empirical reporting stability across 8,688,381 denominator records, identifying which municipal codes maintain stable single-code reporting versus multi-code drift.

![Ambiguity Workspace](docs/screenshots/ambiguity-workspace.png)
_Association dispersion table ranking classifications by Shannon entropy, leading association share, usable code coverage, and 26-year stability._

### 3. Crosswalk Matrix

The matrix visualizes co-occurrence density across the entire catalog, distinguishing dense reporting clusters (such as theft and battery) from sparse offenses.

![Crosswalk Matrix](docs/screenshots/crosswalk-matrix.png)
_Crosswalk matrix displaying 418 observed IUCR / Chicago FBI code pairs and 8,470 year-stratified groups._

### 4. Official FBI NIBRS 2025.0 Taxonomy

An authoritative reference catalog parsed from the FBI NIBRS 2025.0 User Manual specification.

|               NIBRS 2025.0 Offense Directory                |                              Offense Definition & Metadata                              |
| :---------------------------------------------------------: | :-------------------------------------------------------------------------------------: |
|    ![NIBRS Catalog](docs/screenshots/nibrs-catalog.png)     |                   ![NIBRS Detail](docs/screenshots/nibrs-detail.png)                    |
| _Filterable listing of Group A and Group B NIBRS offenses._ | _Official §2.4 definitions and reporting parameters for code 13A (Aggravated Assault)._ |

### 5. Classification Comparison & Detail Inspection

|                         Side-by-Side Comparison Workspace                          |                     Single Classification Detail & Annual Trend                      |
| :--------------------------------------------------------------------------------: | :----------------------------------------------------------------------------------: |
|       ![Classification Compare](docs/screenshots/classification-compare.png)       |         ![Classification Detail](docs/screenshots/classification-detail.png)         |
| _Comparative analysis of IUCR 0460 (Battery - Simple) vs 0486 (Domestic Battery)._ | _Detailed record count and annual distribution for IUCR 0110 (First Degree Murder)._ |

---

## Research Model

The platform enforces strict boundaries between catalog structure and empirical observation:

```mermaid
flowchart LR
  A[City of Chicago IUCR Catalog] -->|Primary description hierarchy| B[IUCR Classifications]
  C[Chicago Crime Records 2001–2026] -->|Server-aggregated counts| D[IUCR × Chicago FBI Field × Year]
  B -->|Observed co-occurrence only| D
  E[FBI UCR/SRS] -. Separate namespace; not loaded .-> F[Future Authoritative Releases]
  G[FBI NIBRS 2025.0 Manual] -. Separate namespace; no crosswalk asserted .-> H[Official Federal Offenses]
```

- **Hierarchy vs Association:** Parent-child relationships (e.g. `HOMICIDE` → `0110 FIRST DEGREE MURDER`) represent official catalog structure. Dashed links represent co-occurrence in police incident records.
- **Empirical Co-occurrence $\neq$ Equivalence:** When records with IUCR `0110` co-occur with FBI field `01A`, this records reporting practice, not formal statutory equivalence.
- **Dispersion Metrics:** Shannon entropy $H(i) = -\sum p_j \log_2(p_j)$ measures how broadly an offense's records are distributed across reporting codes. $H = 0.0$ indicates perfect consistency; higher entropy signals multi-category dispersion.

---

## Repository Structure

```text
crime-taxonomy/
├── apps/
│   └── web/                   # Next.js 16 interactive atlas and research workspaces
│       ├── app/               # Next.js App Router ([...slug], layout, globals)
│       ├── components/        # Atlas canvas/SVG, Ambiguity, NIBRS, Compare workspaces
│       └── public/data/       # Normalized JSON snapshots (IUCR, observations, NIBRS)
├── crates/
│   ├── taxonomy-core/         # Pure Rust domain library (graph algorithms, entropy, cycles)
│   └── taxonomy-api/          # Axum HTTP REST API for taxonomy metadata and search
├── database/
│   ├── migrations/            # PostgreSQL foundation schema (0001_foundation.sql)
│   └── migrate.sh             # Schema migration runner
├── data/
│   ├── manifests/             # Timestamped provenance manifests with SHA-256 hashes
│   ├── normalized/            # Cleaned JSON datasets
│   └── raw/                   # Raw Socrata API dumps and official FBI PDF manuals
├── docs/
│   └── screenshots/           # Application screenshots and visual proofs
├── ingestion/
│   ├── ingest.py              # Ingestion pipeline (httpx, Pydantic, Polars)
│   ├── nibrs.py               # PDF parser for official FBI NIBRS specification
│   ├── derive_metrics.py      # Shannon entropy and dispersion metric calculator
│   └── tests/                 # Ingestion and metric calculation unit tests
├── Makefile                   # Primary developer automation interface
└── package.json               # Monorepo workspace configuration
```

---

## Getting Started

### Prerequisites

- **Node.js** 22+ & **pnpm** 10+
- **Rust** 1.85+ (stable toolchain with `cargo` and `clippy`)
- **Python** 3.12+ with **uv**
- _(Optional)_ **Docker Compose** for PostgreSQL foundation

### 1. Installation

Clone the repository and install dependencies:

```sh
git clone https://github.com/ranajahanzaib/crime-taxonomy.git
cd crime-taxonomy
cp .env.example .env
make setup
```

To verify migrations on a clean local PostgreSQL database, run:

```sh
DATABASE_URL=postgres://crime_taxonomy:local_development_only@localhost:5432/crime_taxonomy sh database/verify-migrations.sh
```

The check applies migrations twice and verifies the migration record and representative schema objects. CI runs the same check against a disposable PostgreSQL service.

### 2. Run Tests & Validation

Run all unit tests across the Rust workspace and Python pipeline:

```sh
make test
```

Run code quality linters:

```sh
make lint
```

This includes Ruff checks for the ingestion code, Clippy for Rust, and ESLint for the web application.

Regenerate the web API types after updating the OpenAPI contract:

```bash
pnpm --filter @crime-taxonomy/web generate:api-types
```

CI runs this command and checks that the generated file is committed in sync with [`docs/openapi.yaml`](docs/openapi.yaml).

Pull requests to `main` also run dependency review against changed manifests and lockfiles. The check blocks newly introduced high and critical severity vulnerabilities.

Format Rust, Python, and web source files, or check formatting without modifying files:

```sh
make format
make format-check
```

Validate the checked-in normalized source snapshots offline:

```sh
make validate-sources
```

Run the browser smoke tests locally (install Chromium once with `pnpm --filter @crime-taxonomy/web exec playwright install chromium`):

```sh
pnpm --filter @crime-taxonomy/web build
pnpm --filter @crime-taxonomy/web test:e2e
```

The responsive and accessibility coverage for the atlas is summarized in the
[atlas accessibility audit](docs/atlas-accessibility.md).

To run the complete GitHub Actions validation sequence locally, including the
browser benchmark and PostgreSQL migration/API checks, run `make ci`. It starts
the local database with Docker Compose and installs Chromium when needed. See
[`CONTRIBUTING.md`](CONTRIBUTING.md) for the individual job targets.

### 3. Build & Run the Web Application

Build the production bundles:

```sh
make build
```

Start the interactive Next.js atlas locally:

```sh
cd apps/web && ./node_modules/.bin/next dev -p 3001
```

Open [http://localhost:3001](http://localhost:3001) in your browser.

See [the deployment guide](docs/deployment.md) for local preview and Cloudflare Workers deployment instructions.

### 4. Run the Rust Taxonomy API

```sh
cargo run --release -p taxonomy-api
```

The API starts on `http://127.0.0.1:8080`.

The OpenAPI contract for the currently implemented routes is available at [`/api/openapi.yaml`](http://127.0.0.1:8080/api/openapi.yaml) while the API is running.

### API exports and request controls

`GET /api/v1/exports/{dataset}` exports the complete matching data. Supported datasets and formats are listed below.

| Dataset | Formats | Filters |
| --- | --- | --- |
| `classifications` | CSV | `system_id`, `release_id`, `q` |
| `crosswalk` | CSV, JSON | `source_system_id`, `target_system_id`, `relationship_type`, `lifecycle` |
| `graph` | JSON, GraphML, SVG, PNG | `system_id`, `release_id` |
| `observations` | CSV, JSON | `source_system_id`, `target_system_id`, `release_id`, `from_year`, `to_year` |
| `evidence` | CSV, JSON | `source_system_id`, `target_system_id`, `relationship_type`, `lifecycle`, `evidence_type` |

Choose a format with `format`, for example `GET /api/v1/exports/graph?format=png&release_id=...`. For observations, `release_id` selects the source snapshot release. Graph exports use the most recently retrieved version of each classification when no release is selected. Hierarchy and temporal edges use the selected versions, while mapping edges retain their stored direction and lifecycle. SVG and 2400 pixel PNG exports use a deterministic circular layout. Visual labels are shown for graphs with up to 100 nodes. PNG files also embed the graph data in a text chunk.

Exports include a manifest with filters, source releases, retrieval dates, snapshot checksums, and relationship and evidence semantics. CSV begins with a manifest record followed by data records. GraphML, SVG, and PNG embed the manifest. JSON includes separate `manifest` and `data` objects. Requests exceeding 10,000 data rows, 2,000 graph nodes, or 20,000 graph edges return 413 without a partial export. Two exports can run concurrently. Additional requests return 429 while both export slots are busy.

`API_REQUEST_TIMEOUT_SECS` sets the request timeout from 1 to 300 seconds and defaults to 30. Successful read responses use private caching for 30 seconds. Health, readiness, exports, and errors use `no-store`. `WEB_ORIGIN` controls the allowed browser origin.

---

## API & Library Usage

### Rust Crate: `taxonomy-core`

The `taxonomy-core` crate provides immutable graph representations, cycle detection, and entropy calculations:

```rust
use taxonomy_core::{
    Classification, Evidence, EvidenceStrength, GraphError,
    Relationship, RelationshipType, ReviewStatus, TaxonomyGraph, shannon_entropy,
};
use std::collections::{BTreeMap, BTreeSet};

fn main() -> Result<(), GraphError> {
    let mut graph = TaxonomyGraph::new();

    // Register classifications in distinct namespaces
    graph.add_classification(Classification {
        id: "city:0110".into(),
        system_id: "chicago-iucr".into(),
        code: "0110".into(),
        title: "FIRST DEGREE MURDER".into(),
        description: None,
        category: Some("HOMICIDE".into()),
        active: true,
    })?;

    // Add verified mappings with supporting evidence
    graph.add_relationship(Relationship {
        source_id: "city:0110".into(),
        target_id: "nibrs:09A".into(),
        relationship_type: RelationshipType::ExactMatch,
        review_status: ReviewStatus::Accepted,
        evidence: vec![Evidence {
            source_url: "https://le.fbi.gov/".into(),
            retrieved_at: "2026-11-29T00:00:00Z".into(),
            supports: true,
            strength: EvidenceStrength::Verified,
            rationale: "Statutory mapping verified against official specification".into(),
        }],
    })?;

    // Compute Shannon entropy for code dispersion
    let mut counts = BTreeMap::new();
    counts.insert("01A".to_string(), 14367);
    let entropy = shannon_entropy(&counts);
    assert_eq!(entropy, Some(0.0));

    Ok(())
}
```

### Axum HTTP Endpoints

The `taxonomy-api` service exposes standardized health, metadata, and graph query endpoints:

```sh
# Health check
curl -s http://127.0.0.1:8080/api/v1/health | jq .
# {
#   "status": "ok",
#   "service": "crime-taxonomy-api",
#   "version": "0.1.0"
# }

# Service metadata & namespaces
curl -s http://127.0.0.1:8080/api/v1/metadata | jq .
# {
#   "api_version": "v1",
#   "graph_engine": "taxonomy-core",
#   "database_configured": false,
#   "namespaces": ["chicago-iucr", "chicago-fbi-field", "fbi-srs", "fbi-nibrs"],
#   "relationship_semantics": "Hierarchy and mappings are distinct; observed associations do not imply equivalence."
# }
```

### Database architecture and current limits

PostgreSQL is the persistence target for versioned classifications, source snapshots, observations, mappings, evidence, reviews, and graph metadata. The Rust API connects to PostgreSQL when `DATABASE_URL` is configured; without it, health and metadata are available, while database-backed routes report that the database is unavailable. The checked-in JSON snapshots served by the static web application are produced by the Python ingestion pipeline. Load a validated snapshot into PostgreSQL with `make db-import` after configuring `DATABASE_URL` and applying migrations.

The current database-backed API exposes health/readiness and metadata, persisted systems and source snapshots, classification listing/search/detail, observations, classification history, global taxonomy changes, release comparisons, persisted classification comparisons, hierarchy, mapping evidence, mappings and review records, graph pages, persisted graph layouts, graph statistics, the sparse crosswalk matrix, and crosswalk coverage. `GET /api/v1/taxonomy/tree?release_id=...` returns bounded pages of a single release’s classifications and stored hierarchy edges incident to each page; crosswalk mappings and inferred relationships are excluded. `GET /api/v1/classifications/{id}/ancestors` and `GET /api/v1/classifications/{id}/descendants` return bounded hierarchy traversals for a required release; both use the same pagination and depth limits as `/hierarchy`. `GET /api/v1/classifications/{id}/neighbors` lists direct incident hierarchy edges from a selected release and persisted crosswalk mappings, preserving stored direction. It supports incoming, outgoing, or both directions and bounded pagination; isolated classifications return an empty page, and no transitive neighbors are inferred. `GET /api/v1/evidence` searches persisted mapping evidence, optionally filtered by source and target systems or evidence type, and returns stable, bounded pages with the associated mapping details. Evidence does not establish equivalence. `GET /api/v1/crosswalk` lists persisted mappings, optionally filtered by source and target systems, relationship type, and lifecycle, with bounded pagination. `GET /api/v1/crosswalk/{id}` returns a persisted mapping with endpoint codes and systems, relationship type, and lifecycle. `GET /api/v1/crosswalk/{id}/evidence` returns its recorded evidence in bounded, newest-first pages; valid mappings without evidence return an empty page, and evidence does not establish equivalence. `GET /api/v1/crosswalk/matrix?source_system_id=...&target_system_id=...` returns stable, bounded pages of sparse concept-pair cells. It reports persisted mapping counts by lifecycle separately from observed record and year counts; blank pairs are omitted, not treated as mappings. `GET /api/v1/crosswalk/flows` aggregates persisted directed mappings by source and target classification for a selected pair of systems. Optional release filters and bounded pagination are supported; mapping and evidence counts remain separate, and observed-record evidence is identified separately. `GET /api/v1/crosswalk/ambiguities` lists source classifications with multiple distinct non-rejected persisted targets for a selected system pair, returns stored mapping statuses, and does not label alternatives as errors or equivalence. `GET /api/v1/changes` returns persisted events with optional system, target release, and change type filters. It orders events newest first and supports bounded pagination; it does not infer changes from retrieval timestamps. `GET /api/v1/releases/compare?from_release_id=...&to_release_id=...` summarizes and paginates persisted events for that exact release pair. `GET /api/v1/compare?source_id=...&source_release_id=...&target_id=...&target_release_id=...` returns the exact stored versions and direct persisted mappings between those concepts, preserving mapping direction, relationship type, and lifecycle. An empty mapping list means no direct mapping is stored; it does not infer equivalence. For release event comparisons, both releases must belong to the same system. An empty result means no events are recorded for the pair; changes are not inferred from snapshots or retrieval timestamps. Crosswalk coverage reports distinct eligible source classifications and separate observed, candidate, accepted, and officially documented ratios; each ratio includes its numerator and denominator. Source and target namespace and release filters are explicit, and an empty source population returns a null ratio. Graph pages are bounded to 500 versioned classifications, can be filtered by system and release, and return stored hierarchy and mapping edges as distinct relationship kinds. An edge appears in a page only when both endpoint concepts are present in that page. `GET /api/v1/graph/neighborhood?release_id=...&classification_id=...` returns the root and its bounded hierarchy neighborhood with shortest hop distances and stored edge directions. It excludes mappings and temporal edges, and returns 413 when node or edge scan bounds are exceeded. `GET /api/v1/graph/layout?release_id=...` returns stored layout coordinates with optional layout name/version filters and bounded pagination; it returns an empty page when no layout is stored and does not calculate coordinates. `GET /api/v1/graph/path` finds the shortest path using only stored hierarchy edges within one release, returns `found=false` when none exists within the requested depth, and applies node and edge scan bounds. The path preserves edge direction and does not imply equivalence. The API and the static workspaces provide exports for their respective persisted and loaded source data.

The Changes route reports when no comparable release history is loaded. At present, the repository has no second authoritative, versioned IUCR source release suitable for a valid comparison, so the application does not claim classification changes or effective dates from retrieval snapshots. See the [source registry and research limits](#source-registry-and-research-limits) for details.

---

## Data Pipeline & Provenance

The ingestion pipeline fetches authoritative snapshots directly from official open-data endpoints and generates cryptographic manifests:

| Dataset                      | Publisher                       | Endpoint / Document         | Extraction                                                  |
| :--------------------------- | :------------------------------ | :-------------------------- | :---------------------------------------------------------- |
| **IUCR Codes**               | City of Chicago                 | Socrata `c7ck-438e`         | 434 codes; preserves string format & leading zeroes         |
| **Crimes (2001–Present)**    | City of Chicago                 | Socrata `ijzp-q8t2`         | Grouped aggregates by IUCR, Chicago FBI field, & year       |
| **NIBRS 2025.0 User Manual** | Federal Bureau of Investigation | Official PDF (`062625.pdf`) | 81 offense codes (71 Group A, 10 Group B), §2.4 definitions |

To refresh data snapshots from the upstream sources:

```sh
make refresh
make derive-analysis
```

Snapshot checksums and retrieval metadata are tracked in `data/manifests/latest.json`.

To publish the checked-in snapshot into PostgreSQL, start the database, apply
the schema migrations, fetch the raw source artifacts in a new checkout, and
import the normalized files:

```sh
make db-up
DATABASE_URL=postgres://crime_taxonomy:local_development_only@localhost:5432/crime_taxonomy sh database/migrate.sh
make refresh derive-analysis
make db-import DATABASE_URL=postgres://crime_taxonomy:local_development_only@localhost:5432/crime_taxonomy
```

The raw source artifacts referenced by the manifest are kept under the ignored
`data/raw/` directory and are not included in Git checkouts. `make refresh`
downloads those artifacts and regenerates the normalized snapshots before the
database import verifies their checksums.

The importer verifies every source file against the manifest before writing.
It records a content-derived ingestion run, source snapshots, versioned
classifications, grouped observations, candidate co-occurrence mappings and
their evidence, curated reviews, and release-to-release changes. Publication
uses one database transaction. Invalid records are stored in
`ingestion_quarantine`, the run is marked failed, and the previously published
data remains intact. The command prints the run ID; resume a failed run with
`DATABASE_URL=... uv run --project ingestion python ingestion/load_postgres.py --resume-run <run-id>`.
Repeating a successful import with unchanged inputs returns the existing run
without duplicating records. Optional human-curated reviews can be supplied in
`data/curated/mapping_reviews.json`; each review identifies source and target
system/code, relationship type, decision, reviewer, rationale, and creation
timestamp, and must refer to an imported mapping.

To propose an upstream snapshot refresh from GitHub Actions, run the manual **Source refresh** workflow. It validates the normalized data and opens a draft pull request only when the snapshots change; a failed refresh does not publish partial files to `main`.

Generate reproducible CSV exports and a JSON snapshot bundle containing the normalized IUCR catalog, observed associations, missing FBI-field observations, association metrics, and versioned NIBRS offense definitions:

```sh
make export
```

The CSV files, `taxonomy_snapshot.json`, and their provenance manifest are written to `data/exports/`. The JSON bundle contains all five normalized datasets, the source manifest and checksums, plus relationship scope notes. The atlas also exports its currently filtered graph as JSON, GraphML, SVG, or high-resolution PNG. Graph JSON includes the applied filters and full source manifest; the catalog, observation, and evidence workspace exports include their applicable query filters and source provenance. The NIBRS export preserves each offense code as a string and includes its release, namespace, definition, and source URL.
The missing FBI-field export is a separate observation denominator, not a semantic crosswalk or evidence that a cross-system mapping is absent.

### Source registry and research limits

| Source | Version or snapshot | Use in this application | Provenance |
| :-- | :-- | :-- | :-- |
| City of Chicago IUCR catalog (`c7ck-438e`) | Retrieved 2026-11-29 | Current catalog labels, hierarchy, active status, and index classification | Raw snapshot checksum and retrieval details are recorded in [`data/manifests/latest.json`](data/manifests/latest.json). |
| Chicago Crimes (`ijzp-q8t2`) | Aggregates retrieved 2026-11-29 | Grouped co-occurrence counts by IUCR, Chicago-published FBI field, and year | Aggregated source snapshot and checksum are recorded in the manifest; individual incident records are not included. |
| FBI NIBRS User Manual | Release 2025.0; published 2025-06-23 | Federal NIBRS offense names, groups, categories, and definitions | PDF URL, release, checksum, and parser details are recorded in the manifest. |

The Chicago-published FBI field is kept in its own namespace. Its co-occurrence with an IUCR code describes reporting in the Chicago dataset; it does not establish semantic equivalence to FBI Summary Reporting System (SRS) or NIBRS classifications. The FBI SRS catalog is not loaded in this application, and no SRS crosswalk is asserted.

The manifest's retrieval timestamp identifies when a snapshot was acquired. It does not establish when a classification became effective. The checked-in source history does not provide a complete set of authoritative historical releases, so changes between retrieval snapshots must not be presented as official effective-date changes. Dataset contents may be revised by publishers; the City of Chicago's data disclaimer below applies.

These sources support the specific catalog and aggregate analyses described above. Their presence does not imply that every jurisdiction, offense, or historical period is covered or that observed reporting relationships are legally equivalent classifications. Licensing and reuse terms remain those of the source publishers; consult each publisher's current terms before redistributing source material.

---

## Official City of Chicago Data Disclaimer

> _This site provides applications using data that has been modified for use from its original source, www.cityofchicago.org, the official website of the City of Chicago. The City of Chicago makes no claims as to the content, accuracy, timeliness, or completeness of any of the data provided at this site. The data provided at this site is subject to change at any time. It is understood that the data provided at this site is being used at one's own risk._

---

## License & Custom Work

[![Hire me](https://img.shields.io/badge/Open%20to%20work-work%40withrana.com-brightgreen)](mailto:work@withrana.com) [![LinkedIn](https://img.shields.io/badge/LinkedIn-workwithrana-0A66C2?style=flat&logo=linkedin&logoColor=white)](https://www.linkedin.com/in/workwithrana)
[![Upwork](https://img.shields.io/badge/Upwork-Hire%20Me-14A800?style=flat&logo=upwork&logoColor=white)](https://www.upwork.com/freelancers/~01bbcf6edb91a8df5f)
[![Contra](https://img.shields.io/badge/Contra-Hire%20Me-000000?style=flat)](https://contra.com/ranajahanzaib/)

**License:** [MIT](LICENSE). Free for personal, academic, and commercial use.

**Author:** Rana Jahanzaib

**Need this built for your stack?** Email me what you're working on: [work@withrana.com](mailto:work@withrana.com)
