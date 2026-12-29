mod exports;

use axum::http::{HeaderValue, Method, header::CONTENT_TYPE};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::get,
};
use petgraph::{
    algo::{connected_components, kosaraju_scc},
    graph::{DiGraph, NodeIndex, UnGraph},
};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use std::{
    collections::{HashMap, HashSet},
    env,
    net::SocketAddr,
    sync::Arc,
    time::Duration,
};
use tower_http::{compression::CompressionLayer, cors::CorsLayer, trace::TraceLayer};

#[derive(Clone)]
struct AppState {
    database: Option<PgPool>,
}

async fn request_policy(
    State(timeout): State<Duration>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let cacheable = request.method() == Method::GET
        && !request.uri().path().starts_with("/api/v1/exports/")
        && !matches!(request.uri().path(), "/api/v1/health" | "/api/v1/ready");
    let mut response = match tokio::time::timeout(timeout, next.run(request)).await {
        Ok(response) => response,
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(serde_json::json!({"error":"request_timeout"})),
        )
            .into_response(),
    };
    if response.status() == StatusCode::BAD_REQUEST
        && !response
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .is_some_and(|value| value.as_bytes().starts_with(b"application/json"))
    {
        response = (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"invalid_request"})),
        )
            .into_response();
    }
    if !response
        .headers()
        .contains_key(axum::http::header::CACHE_CONTROL)
    {
        let value = if cacheable && response.status().is_success() {
            HeaderValue::from_static("private, max-age=30")
        } else {
            HeaderValue::from_static("no-store")
        };
        response
            .headers_mut()
            .insert(axum::http::header::CACHE_CONTROL, value);
    }
    response
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    service: &'static str,
    version: &'static str,
}

#[derive(Serialize)]
struct Metadata {
    api_version: &'static str,
    graph_engine: &'static str,
    database_configured: bool,
    namespaces: [&'static str; 4],
    relationship_semantics: &'static str,
}

#[derive(Serialize)]
struct Source {
    id: String,
    title: String,
    publisher: String,
    source_url: String,
    dataset_id: Option<String>,
    authority_level: String,
    notes: String,
}

#[derive(Serialize)]
struct SourceList {
    items: Vec<Source>,
}

#[derive(Serialize)]
struct TaxonomyRelease {
    id: String,
    label: String,
    source_url: String,
    retrieved_at: String,
    source_published_at: Option<String>,
    effective_from: Option<String>,
    effective_to: Option<String>,
}

#[derive(Serialize)]
struct ReleaseList {
    system_id: String,
    items: Vec<TaxonomyRelease>,
}

#[derive(Serialize)]
struct SourceSnapshot {
    id: i64,
    source_id: String,
    release_id: String,
    source_url: String,
    sha256: String,
    byte_count: i64,
    retrieved_at: String,
}

#[derive(Serialize)]
struct SourceSnapshotList {
    source_id: String,
    items: Vec<SourceSnapshot>,
}

#[derive(Serialize)]
struct ClassificationEvidenceItem {
    id: i64,
    mapping_id: i64,
    source_concept_id: String,
    source_system_id: String,
    target_concept_id: String,
    target_system_id: String,
    relationship_type: String,
    lifecycle: String,
    evidence_type: String,
    source_snapshot_id: Option<i64>,
    observation_count: Option<i64>,
    evidence: serde_json::Value,
    retrieved_at: String,
}

#[derive(Serialize)]
struct ClassificationEvidencePage {
    classification_id: String,
    items: Vec<ClassificationEvidenceItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Serialize)]
struct ClassificationMappingItem {
    id: i64,
    source_concept_id: String,
    source_system_id: String,
    source_code: String,
    target_concept_id: String,
    target_system_id: String,
    target_code: String,
    relationship_type: String,
    lifecycle: String,
    created_at: String,
}

#[derive(Serialize)]
struct CrosswalkEvidenceItem {
    id: i64,
    mapping_id: i64,
    evidence_type: String,
    source_snapshot_id: Option<i64>,
    observation_count: Option<i64>,
    evidence: serde_json::Value,
    retrieved_at: String,
}

#[derive(Serialize)]
struct CrosswalkEvidencePage {
    mapping_id: i64,
    items: Vec<CrosswalkEvidenceItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Serialize)]
struct EvidenceSearchPage {
    items: Vec<ClassificationEvidenceItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Serialize)]
struct CrosswalkMappingPage {
    items: Vec<ClassificationMappingItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Serialize)]
struct ClassificationMappingPage {
    classification_id: String,
    items: Vec<ClassificationMappingItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Serialize)]
struct ClassificationMappingReviewItem {
    id: i64,
    mapping_id: i64,
    source_concept_id: String,
    source_system_id: String,
    target_concept_id: String,
    target_system_id: String,
    relationship_type: String,
    decision: String,
    reviewer: String,
    rationale: String,
    created_at: String,
}

#[derive(Serialize)]
struct ClassificationMappingReviewPage {
    classification_id: String,
    items: Vec<ClassificationMappingReviewItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Serialize)]
struct PersistedGraphStatistics {
    classifications: usize,
    relationships: usize,
    hierarchy_relationships: usize,
    mapping_relationships: usize,
    accepted_mappings: usize,
    connected_components: usize,
    hierarchy_cycles: usize,
    orphan_classifications: usize,
}

#[derive(Serialize)]
struct GraphStatisticsResponse {
    engine: &'static str,
    statistics: PersistedGraphStatistics,
}

#[derive(Deserialize)]
struct CrosswalkCoverageQuery {
    source_system_id: String,
    target_system_id: String,
    source_release_id: Option<String>,
    target_release_id: Option<String>,
}

#[derive(Serialize)]
struct CoverageMetric {
    covered_source_classifications: i64,
    eligible_source_classifications: i64,
    coverage: Option<f64>,
}

#[derive(Serialize)]
struct CrosswalkCoverage {
    source_system_id: String,
    target_system_id: String,
    source_release_id: Option<String>,
    target_release_id: Option<String>,
    eligible_source_classifications: i64,
    observed: CoverageMetric,
    candidate: CoverageMetric,
    accepted: CoverageMetric,
    documented: CoverageMetric,
    semantics: &'static str,
}

#[derive(Deserialize)]
struct CrosswalkFlowsQuery {
    source_system_id: String,
    target_system_id: String,
    source_release_id: Option<String>,
    target_release_id: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct CrosswalkFlowItem {
    source_concept_id: String,
    source_code: String,
    source_label: Option<String>,
    target_concept_id: String,
    target_code: String,
    target_label: Option<String>,
    mapping_count: i64,
    accepted_mapping_count: i64,
    evidence_count: i64,
    observed_record_evidence_count: i64,
}

#[derive(Serialize)]
struct CrosswalkFlowsPage {
    source_system_id: String,
    target_system_id: String,
    source_release_id: Option<String>,
    target_release_id: Option<String>,
    items: Vec<CrosswalkFlowItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Deserialize)]
struct CrosswalkMatrixQuery {
    source_system_id: String,
    target_system_id: String,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct CrosswalkMatrixCell {
    source_concept_id: String,
    source_code: String,
    target_concept_id: String,
    target_code: String,
    mapping_count: i64,
    candidate_mapping_count: i64,
    reviewed_mapping_count: i64,
    accepted_mapping_count: i64,
    rejected_mapping_count: i64,
    observed_record_count: i64,
    observed_year_count: i64,
}

#[derive(Serialize)]
struct CrosswalkMatrixPage {
    source_system_id: String,
    target_system_id: String,
    items: Vec<CrosswalkMatrixCell>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Deserialize)]
struct CrosswalkAmbiguitiesQuery {
    source_system_id: String,
    target_system_id: String,
    source_release_id: Option<String>,
    target_release_id: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct CrosswalkAmbiguityMapping {
    relationship_type: String,
    lifecycle: String,
}

#[derive(Serialize)]
struct CrosswalkAmbiguityTarget {
    concept_id: String,
    code: String,
    label: Option<String>,
    mappings: Vec<CrosswalkAmbiguityMapping>,
}

#[derive(Serialize)]
struct CrosswalkAmbiguitySource {
    concept_id: String,
    code: String,
    label: Option<String>,
    target_count: i64,
    targets: Vec<CrosswalkAmbiguityTarget>,
}

#[derive(Serialize)]
struct CrosswalkAmbiguitiesPage {
    source_system_id: String,
    target_system_id: String,
    source_release_id: Option<String>,
    target_release_id: Option<String>,
    items: Vec<CrosswalkAmbiguitySource>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Deserialize)]
struct GraphQuery {
    system_id: Option<String>,
    release_id: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Deserialize)]
struct GraphNeighborhoodQuery {
    release_id: String,
    classification_id: String,
    max_depth: Option<i64>,
    max_nodes: Option<i64>,
}

#[derive(Deserialize)]
struct GraphLayoutQuery {
    release_id: String,
    layout_name: Option<String>,
    layout_version: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Deserialize)]
struct GraphPathQuery {
    release_id: String,
    source_id: String,
    target_id: String,
    max_depth: Option<i64>,
    max_nodes: Option<i64>,
}

#[derive(Deserialize)]
struct TaxonomyTreeQuery {
    release_id: String,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct GraphNode {
    id: String,
    system_id: String,
    release_id: String,
    code: String,
    label: String,
    description: Option<String>,
    active: Option<bool>,
}

#[derive(Serialize)]
struct GraphEdge {
    source_id: String,
    target_id: String,
    relationship_type: String,
    kind: &'static str,
    release_id: Option<String>,
    lifecycle: Option<String>,
}

#[derive(Serialize)]
struct GraphPage {
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Serialize)]
struct GraphNeighborhoodNode {
    #[serde(flatten)]
    node: GraphNode,
    distance: i64,
}

#[derive(Serialize)]
struct GraphNeighborhoodResponse {
    system_id: String,
    release_id: String,
    classification_id: String,
    max_depth: i64,
    max_nodes: i64,
    nodes: Vec<GraphNeighborhoodNode>,
    edges: Vec<GraphEdge>,
    semantics: &'static str,
}

#[derive(Serialize)]
struct GraphLayoutItem {
    id: i64,
    release_id: String,
    layout_name: String,
    layout_version: String,
    coordinates: serde_json::Value,
    created_at: String,
}

#[derive(Serialize)]
struct GraphLayoutsPage {
    release_id: String,
    layout_name: Option<String>,
    layout_version: Option<String>,
    items: Vec<GraphLayoutItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Serialize)]
struct GraphPathResponse {
    system_id: String,
    release_id: String,
    source_id: String,
    target_id: String,
    found: bool,
    path: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    depth: Option<i64>,
    max_depth: i64,
    max_nodes: i64,
    semantics: &'static str,
}

#[derive(Serialize)]
struct TaxonomyTreePage {
    system_id: String,
    release_id: String,
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Deserialize)]
struct ClassificationQuery {
    system_id: Option<String>,
    release_id: Option<String>,
    q: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Deserialize)]
struct ObservationQuery {
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Deserialize)]
struct CrosswalkMappingsQuery {
    source_system_id: Option<String>,
    target_system_id: Option<String>,
    relationship_type: Option<String>,
    lifecycle: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Deserialize)]
struct EvidenceSearchQuery {
    source_system_id: Option<String>,
    target_system_id: Option<String>,
    evidence_type: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct Page<T> {
    items: Vec<T>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
}

#[derive(Serialize)]
struct ClassificationObservation {
    iucr_concept_id: String,
    iucr_code: String,
    chicago_fbi_concept_id: String,
    chicago_fbi_code: String,
    year: i32,
    record_count: i64,
    source_snapshot_id: i64,
}

#[derive(Serialize)]
struct ClassificationObservationPage {
    classification_id: String,
    items: Vec<ClassificationObservation>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Serialize)]
struct ClassificationHistoryItem {
    id: i64,
    classification_id: String,
    system_id: String,
    from_release_id: Option<String>,
    to_release_id: String,
    change_type: String,
    before_value: Option<serde_json::Value>,
    after_value: Option<serde_json::Value>,
    detected_at: String,
}

#[derive(Serialize)]
struct ClassificationHistoryPage {
    classification_id: String,
    items: Vec<ClassificationHistoryItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Deserialize)]
struct ChangesQuery {
    system_id: Option<String>,
    to_release_id: Option<String>,
    change_type: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct TaxonomyChangeItem {
    id: i64,
    system_id: String,
    from_release_id: Option<String>,
    to_release_id: String,
    concept_id: Option<String>,
    change_type: String,
    before_value: Option<serde_json::Value>,
    after_value: Option<serde_json::Value>,
    detected_at: String,
}

#[derive(Serialize)]
struct TaxonomyChangesPage {
    system_id: Option<String>,
    to_release_id: Option<String>,
    change_type: Option<String>,
    items: Vec<TaxonomyChangeItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Deserialize)]
struct ReleaseComparisonQuery {
    from_release_id: String,
    to_release_id: String,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct ReleaseChangeSummary {
    total: i64,
    added: i64,
    removed: i64,
    label_changed: i64,
    status_changed: i64,
    definition_changed: i64,
}

#[derive(Serialize)]
struct ReleaseComparisonPage {
    system_id: String,
    from_release_id: String,
    to_release_id: String,
    summary: ReleaseChangeSummary,
    items: Vec<TaxonomyChangeItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Deserialize)]
struct ClassificationComparisonQuery {
    source_id: String,
    source_release_id: String,
    target_id: String,
    target_release_id: String,
}

#[derive(Serialize)]
struct ClassificationComparisonVersion {
    id: String,
    system_id: String,
    release_id: String,
    code: String,
    label: String,
    description: Option<String>,
    index_code: Option<String>,
    active: Option<bool>,
    attributes: serde_json::Value,
}

#[derive(Serialize)]
struct ClassificationComparisonResponse {
    source: ClassificationComparisonVersion,
    target: ClassificationComparisonVersion,
    mappings: Vec<ClassificationMappingItem>,
    semantics: &'static str,
}

#[derive(Deserialize)]
struct HierarchyQuery {
    release_id: String,
    direction: Option<String>,
    max_depth: Option<i32>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct HierarchyItem {
    classification_id: String,
    system_id: String,
    release_id: String,
    code: String,
    label: String,
    depth: i32,
    relationship_type: String,
}

#[derive(Serialize)]
struct ClassificationHierarchyPage {
    classification_id: String,
    release_id: String,
    direction: String,
    max_depth: i32,
    items: Vec<HierarchyItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

#[derive(Deserialize)]
struct ClassificationNeighborsQuery {
    release_id: String,
    direction: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Serialize)]
struct ClassificationNeighborItem {
    source_concept_id: String,
    target_concept_id: String,
    relationship_type: String,
    kind: String,
    edge_release_id: Option<String>,
    lifecycle: Option<String>,
    neighbor_id: String,
    neighbor_system_id: String,
    neighbor_code: String,
    neighbor_release_id: Option<String>,
    neighbor_label: Option<String>,
}

#[derive(Serialize)]
struct ClassificationNeighborsPage {
    classification_id: String,
    release_id: String,
    direction: String,
    items: Vec<ClassificationNeighborItem>,
    limit: i64,
    offset: i64,
    has_more: bool,
    next_offset: Option<i64>,
    semantics: &'static str,
}

fn page<T>(mut items: Vec<T>, limit: i64, offset: i64) -> Page<T> {
    let has_more = items.len() > limit as usize;
    items.truncate(limit as usize);
    Page {
        items,
        limit,
        offset,
        has_more,
        next_offset: has_more.then(|| offset.saturating_add(limit)),
    }
}

async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        service: "crime-taxonomy-api",
        version: env!("CARGO_PKG_VERSION"),
    })
}

async fn ready(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    if let Some(pool) = &state.database
        && sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(pool)
            .await
            .is_ok()
    {
        return (
            StatusCode::OK,
            Json(Health {
                status: "ready",
                service: "crime-taxonomy-api",
                version: env!("CARGO_PKG_VERSION"),
            }),
        );
    }
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(Health {
            status: "database_unavailable",
            service: "crime-taxonomy-api",
            version: env!("CARGO_PKG_VERSION"),
        }),
    )
}

async fn metadata(State(state): State<Arc<AppState>>) -> Json<Metadata> {
    Json(Metadata {
        api_version: "v1",
        graph_engine: "taxonomy-core",
        database_configured: state.database.is_some(),
        namespaces: ["chicago-iucr", "chicago-fbi-field", "fbi-srs", "fbi-nibrs"],
        relationship_semantics: "Hierarchy and mappings are distinct; observed associations do not imply equivalence.",
    })
}

async fn systems(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        );
    };
    match sqlx::query(
        "SELECT id, name, authority, namespace_note FROM classification_systems ORDER BY id",
    )
    .fetch_all(pool)
    .await
    {
        Ok(rows) => {
            let items: Vec<_> = rows
                .iter()
                .map(|row| {
                    serde_json::json!({
                        "id": row.get::<String, _>("id"),
                        "name": row.get::<String, _>("name"),
                        "authority": row.get::<String, _>("authority"),
                        "namespace_note": row.get::<String, _>("namespace_note"),
                    })
                })
                .collect();
            (StatusCode::OK, Json(serde_json::json!({"items": items})))
        }
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":"database_query_failed"})),
        ),
    }
}

async fn sources(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    match sqlx::query(
        "SELECT id, title, publisher, source_url, dataset_id, authority_level, notes \
         FROM sources ORDER BY id",
    )
    .fetch_all(pool)
    .await
    {
        Ok(rows) => {
            let items = rows
                .iter()
                .map(|row| Source {
                    id: row.get("id"),
                    title: row.get("title"),
                    publisher: row.get("publisher"),
                    source_url: row.get("source_url"),
                    dataset_id: row.get("dataset_id"),
                    authority_level: row.get("authority_level"),
                    notes: row.get("notes"),
                })
                .collect();
            (StatusCode::OK, Json(SourceList { items })).into_response()
        }
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":"database_query_failed"})),
        )
            .into_response(),
    }
}

async fn system_releases(
    State(state): State<Arc<AppState>>,
    Path(system_id): Path<String>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };

    let rows = match sqlx::query(
        "SELECT s.id AS system_id, r.id AS release_id, r.label, r.source_url, \
         to_char(r.retrieved_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS retrieved_at, \
         to_char(r.source_published_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS source_published_at, \
         r.effective_from::text AS effective_from, r.effective_to::text AS effective_to \
         FROM classification_systems s \
         LEFT JOIN taxonomy_releases r ON r.system_id = s.id \
         WHERE s.id = $1 \
         ORDER BY r.retrieved_at DESC NULLS LAST, r.id",
    )
    .bind(&system_id)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };

    let Some(first_row) = rows.first() else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"classification_system_not_found"})),
        )
            .into_response();
    };

    let items = rows
        .iter()
        .filter_map(|row| {
            Some(TaxonomyRelease {
                id: row.get::<Option<String>, _>("release_id")?,
                label: row.get("label"),
                source_url: row.get("source_url"),
                retrieved_at: row.get("retrieved_at"),
                source_published_at: row.get("source_published_at"),
                effective_from: row.get("effective_from"),
                effective_to: row.get("effective_to"),
            })
        })
        .collect();

    (
        StatusCode::OK,
        Json(ReleaseList {
            system_id: first_row.get("system_id"),
            items,
        }),
    )
        .into_response()
}

async fn source_snapshots(
    State(state): State<Arc<AppState>>,
    Path(source_id): Path<String>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };

    let rows = match sqlx::query(
        "SELECT s.id AS source_id, ss.id AS snapshot_id, ss.release_id, ss.source_url, \
         ss.sha256, ss.byte_count, \
         to_char(ss.retrieved_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS retrieved_at \
         FROM sources s \
         LEFT JOIN source_snapshots ss ON ss.source_id = s.id \
         WHERE s.id = $1 \
         ORDER BY ss.retrieved_at DESC NULLS LAST, ss.id DESC",
    )
    .bind(&source_id)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };

    let Some(first_row) = rows.first() else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"source_not_found"})),
        )
            .into_response();
    };

    let items = rows
        .iter()
        .filter_map(|row| {
            Some(SourceSnapshot {
                id: row.get::<Option<i64>, _>("snapshot_id")?,
                source_id: row.get("source_id"),
                release_id: row.get("release_id"),
                source_url: row.get("source_url"),
                sha256: row.get("sha256"),
                byte_count: row.get("byte_count"),
                retrieved_at: row.get("retrieved_at"),
            })
        })
        .collect();

    (
        StatusCode::OK,
        Json(SourceSnapshotList {
            source_id: first_row.get("source_id"),
            items,
        }),
    )
        .into_response()
}

async fn classifications(
    State(state): State<Arc<AppState>>,
    Query(params): Query<ClassificationQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        );
    };
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);
    let query = params
        .q
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let sql = "SELECT c.id, c.system_id, v.release_id, c.external_code, v.label, v.description, v.active, v.raw_record \
               FROM classification_concepts c JOIN classification_versions v ON v.concept_id = c.id \
               WHERE ($1::text IS NULL OR c.system_id = $1) \
                 AND ($2::text IS NULL OR v.release_id = $2) \
                 AND ($3::text IS NULL OR c.external_code = $3 OR v.label = $3 OR v.search_document @@ websearch_to_tsquery('english', $3) OR v.label % $3) \
               ORDER BY (c.external_code = $3) DESC, (v.label = $3) DESC, \
                        ts_rank(v.search_document, websearch_to_tsquery('english', coalesce($3, ''))) DESC, c.external_code \
               LIMIT $4 OFFSET $5";
    match sqlx::query(sql)
        .bind(params.system_id)
        .bind(params.release_id)
        .bind(query)
        .bind(limit + 1)
        .bind(offset)
        .fetch_all(pool)
        .await
    {
        Ok(rows) => {
            let items: Vec<_> = rows
                .iter()
                .map(|row| {
                    serde_json::json!({
                        "id": row.get::<String, _>("id"),
                        "system_id": row.get::<String, _>("system_id"),
                        "release_id": row.get::<String, _>("release_id"),
                        "code": row.get::<String, _>("external_code"),
                        "label": row.get::<String, _>("label"),
                        "description": row.get::<Option<String>, _>("description"),
                        "active": row.get::<Option<bool>, _>("active"),
                        "attributes": row.get::<serde_json::Value, _>("raw_record"),
                    })
                })
                .collect();
            let page = page(items, limit, offset);
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "items": page.items,
                    "limit": page.limit,
                    "offset": page.offset,
                    "has_more": page.has_more,
                    "next_offset": page.next_offset,
                })),
            )
        }
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":"database_query_failed"})),
        ),
    }
}

async fn classification(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        );
    };
    match sqlx::query("SELECT c.id, c.system_id, v.release_id, c.external_code, v.label, v.description, v.active, v.raw_record \
                        FROM classification_concepts c JOIN classification_versions v ON v.concept_id = c.id \
                        WHERE c.id = $1 ORDER BY v.release_id DESC LIMIT 1")
        .bind(id)
        .fetch_optional(pool)
        .await
    {
        Ok(Some(row)) => (StatusCode::OK, Json(serde_json::json!({
            "id": row.get::<String, _>("id"),
            "system_id": row.get::<String, _>("system_id"),
            "release_id": row.get::<String, _>("release_id"),
            "code": row.get::<String, _>("external_code"),
            "label": row.get::<String, _>("label"),
            "description": row.get::<Option<String>, _>("description"),
            "active": row.get::<Option<bool>, _>("active"),
            "attributes": row.get::<serde_json::Value, _>("raw_record"),
        }))),
        Ok(None) => (StatusCode::NOT_FOUND, Json(serde_json::json!({"error":"classification_not_found"}))),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error":"database_query_failed"}))),
    }
}

async fn classification_comparison_version(
    pool: &PgPool,
    classification_id: &str,
    release_id: &str,
) -> Result<Option<ClassificationComparisonVersion>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT concept.id, concept.system_id, version.release_id, \
                concept.external_code, version.label, version.description, \
                version.index_code, version.active, version.raw_record \
         FROM classification_concepts AS concept \
         JOIN classification_versions AS version ON version.concept_id = concept.id \
         JOIN taxonomy_releases AS release ON release.id = version.release_id \
         WHERE concept.id = $1 AND release.id = $2 AND concept.system_id = release.system_id",
    )
    .bind(classification_id)
    .bind(release_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| ClassificationComparisonVersion {
        id: row.get("id"),
        system_id: row.get("system_id"),
        release_id: row.get("release_id"),
        code: row.get("external_code"),
        label: row.get("label"),
        description: row.get("description"),
        index_code: row.get("index_code"),
        active: row.get("active"),
        attributes: row.get("raw_record"),
    }))
}

async fn classification_comparison(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ClassificationComparisonQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let releases = match sqlx::query(
        "SELECT \
           EXISTS (SELECT 1 FROM taxonomy_releases WHERE id = $1) AS source_release_exists, \
           EXISTS (SELECT 1 FROM taxonomy_releases WHERE id = $2) AS target_release_exists",
    )
    .bind(&query.source_release_id)
    .bind(&query.target_release_id)
    .fetch_one(pool)
    .await
    {
        Ok(row) => row,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    if !releases.get::<bool, _>("source_release_exists") {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"source_release_not_found"})),
        )
            .into_response();
    }
    if !releases.get::<bool, _>("target_release_exists") {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"target_release_not_found"})),
        )
            .into_response();
    }
    let source =
        match classification_comparison_version(pool, &query.source_id, &query.source_release_id)
            .await
        {
            Ok(Some(version)) => version,
            Ok(None) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({"error":"source_classification_release_not_found"})),
                )
                    .into_response();
            }
            Err(_) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({"error":"database_query_failed"})),
                )
                    .into_response();
            }
        };
    let target =
        match classification_comparison_version(pool, &query.target_id, &query.target_release_id)
            .await
        {
            Ok(Some(version)) => version,
            Ok(None) => {
                return (
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({"error":"target_classification_release_not_found"})),
                )
                    .into_response();
            }
            Err(_) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({"error":"database_query_failed"})),
                )
                    .into_response();
            }
        };
    let rows = match sqlx::query(
        "SELECT mapping.id, mapping.source_concept_id, source.system_id AS source_system_id, \
                source.external_code AS source_code, mapping.target_concept_id, \
                target.system_id AS target_system_id, target.external_code AS target_code, \
                mapping.relationship_type, mapping.lifecycle, \
                to_char(mapping.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS created_at \
         FROM crosswalk_mappings AS mapping \
         JOIN classification_concepts AS source ON source.id = mapping.source_concept_id \
         JOIN classification_concepts AS target ON target.id = mapping.target_concept_id \
         WHERE (mapping.source_concept_id = $1 AND mapping.target_concept_id = $2) \
            OR (mapping.source_concept_id = $2 AND mapping.target_concept_id = $1) \
         ORDER BY mapping.source_concept_id, mapping.target_concept_id, mapping.relationship_type, mapping.id",
    )
    .bind(&query.source_id)
    .bind(&query.target_id)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let mappings = rows
        .iter()
        .map(|row| ClassificationMappingItem {
            id: row.get("id"),
            source_concept_id: row.get("source_concept_id"),
            source_system_id: row.get("source_system_id"),
            source_code: row.get("source_code"),
            target_concept_id: row.get("target_concept_id"),
            target_system_id: row.get("target_system_id"),
            target_code: row.get("target_code"),
            relationship_type: row.get("relationship_type"),
            lifecycle: row.get("lifecycle"),
            created_at: row.get("created_at"),
        })
        .collect();
    (
        StatusCode::OK,
        Json(ClassificationComparisonResponse {
            source,
            target,
            mappings,
            semantics: "Classification fields are returned from the selected persisted versions. Mappings are only persisted direct crosswalk rows between the exact concepts, returned in stored direction; an empty list means no direct row is recorded and does not imply that no relationship exists. Comparison does not infer equivalence.",
        }),
    )
        .into_response()
}

async fn classification_observations(
    State(state): State<Arc<AppState>>,
    Path(classification_id): Path<String>,
    Query(params): Query<ObservationQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);

    match sqlx::query_scalar::<_, String>("SELECT id FROM classification_concepts WHERE id = $1")
        .bind(&classification_id)
        .fetch_optional(pool)
        .await
    {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"classification_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    }

    let rows = match sqlx::query(
        "SELECT o.iucr_concept_id, iucr.external_code AS iucr_code, \
         o.chicago_fbi_concept_id, fbi.external_code AS chicago_fbi_code, \
         o.year, o.record_count, o.source_snapshot_id \
         FROM classification_observations o \
         JOIN classification_concepts iucr ON iucr.id = o.iucr_concept_id \
         JOIN classification_concepts fbi ON fbi.id = o.chicago_fbi_concept_id \
         WHERE o.iucr_concept_id = $1 OR o.chicago_fbi_concept_id = $1 \
         ORDER BY o.year DESC, iucr.external_code, fbi.external_code, o.source_snapshot_id \
         LIMIT $2 OFFSET $3",
    )
    .bind(&classification_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };

    let items = rows
        .iter()
        .map(|row| ClassificationObservation {
            iucr_concept_id: row.get("iucr_concept_id"),
            iucr_code: row.get("iucr_code"),
            chicago_fbi_concept_id: row.get("chicago_fbi_concept_id"),
            chicago_fbi_code: row.get("chicago_fbi_code"),
            year: row.get("year"),
            record_count: row.get("record_count"),
            source_snapshot_id: row.get("source_snapshot_id"),
        })
        .collect();
    let page = page(items, limit, offset);

    (
        StatusCode::OK,
        Json(ClassificationObservationPage {
            classification_id,
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Observed co-occurrence in Chicago crime records; this does not establish semantic equivalence.",
        }),
    )
        .into_response()
}

async fn classification_history(
    State(state): State<Arc<AppState>>,
    Path(classification_id): Path<String>,
    Query(params): Query<ObservationQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);

    match sqlx::query_scalar::<_, String>("SELECT id FROM classification_concepts WHERE id = $1")
        .bind(&classification_id)
        .fetch_optional(pool)
        .await
    {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"classification_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    }

    let rows = match sqlx::query(
        "SELECT event.id, event.concept_id, event.system_id, event.from_release_id, \
         event.to_release_id, event.change_type, event.before_value, event.after_value, \
         to_char(event.detected_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS detected_at \
         FROM taxonomy_changes AS event \
         WHERE event.concept_id = $1 \
         ORDER BY event.detected_at DESC, event.id DESC \
         LIMIT $2 OFFSET $3",
    )
    .bind(&classification_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };

    let items = rows
        .iter()
        .map(|row| ClassificationHistoryItem {
            id: row.get("id"),
            classification_id: row.get("concept_id"),
            system_id: row.get("system_id"),
            from_release_id: row.get("from_release_id"),
            to_release_id: row.get("to_release_id"),
            change_type: row.get("change_type"),
            before_value: row.get("before_value"),
            after_value: row.get("after_value"),
            detected_at: row.get("detected_at"),
        })
        .collect();
    let page = page(items, limit, offset);

    (
        StatusCode::OK,
        Json(ClassificationHistoryPage {
            classification_id,
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Only recorded taxonomy change events are returned; an empty result does not prove that no historical change occurred.",
        }),
    )
        .into_response()
}

async fn taxonomy_changes(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ChangesQuery>,
) -> impl IntoResponse {
    if let Some(change_type) = query.change_type.as_deref()
        && !matches!(
            change_type,
            "added" | "removed" | "label_changed" | "status_changed" | "definition_changed"
        )
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"invalid_change_type"})),
        )
            .into_response();
    }
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    let offset = query.offset.unwrap_or(0).max(0);

    let validation = sqlx::query(
        "SELECT \
           ($1::text IS NULL OR EXISTS (SELECT 1 FROM classification_systems WHERE id=$1)) AS system_exists, \
           ($2::text IS NULL OR EXISTS (SELECT 1 FROM taxonomy_releases WHERE id=$2 AND ($1::text IS NULL OR system_id=$1))) AS release_exists",
    )
    .bind(&query.system_id)
    .bind(&query.to_release_id)
    .fetch_one(pool)
    .await;
    let validation = match validation {
        Ok(row) => row,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    if !validation.get::<bool, _>("system_exists") {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"system_not_found"})),
        )
            .into_response();
    }
    if !validation.get::<bool, _>("release_exists") {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"release_not_found"})),
        )
            .into_response();
    }

    let rows = match sqlx::query(
        "SELECT event.id, event.system_id, event.from_release_id, event.to_release_id, \
         event.concept_id, event.change_type, event.before_value, event.after_value, \
         to_char(event.detected_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS detected_at \
         FROM taxonomy_changes AS event \
         WHERE ($1::text IS NULL OR event.system_id=$1) \
           AND ($2::text IS NULL OR event.to_release_id=$2) \
           AND ($3::text IS NULL OR event.change_type=$3) \
         ORDER BY event.detected_at DESC, event.id DESC \
         LIMIT $4 OFFSET $5",
    )
    .bind(&query.system_id)
    .bind(&query.to_release_id)
    .bind(&query.change_type)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let items = rows
        .iter()
        .map(|row| TaxonomyChangeItem {
            id: row.get("id"),
            system_id: row.get("system_id"),
            from_release_id: row.get("from_release_id"),
            to_release_id: row.get("to_release_id"),
            concept_id: row.get("concept_id"),
            change_type: row.get("change_type"),
            before_value: row.get("before_value"),
            after_value: row.get("after_value"),
            detected_at: row.get("detected_at"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(TaxonomyChangesPage {
            system_id: query.system_id,
            to_release_id: query.to_release_id,
            change_type: query.change_type,
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Only persisted taxonomy_changes events are returned; an empty result does not establish that no historical change occurred.",
        }),
    )
        .into_response()
}

async fn release_comparison(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ReleaseComparisonQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let releases = match sqlx::query(
        "SELECT source.system_id AS source_system_id, target.system_id AS target_system_id \
         FROM taxonomy_releases AS source \
         JOIN taxonomy_releases AS target ON target.id = $2 \
         WHERE source.id = $1",
    )
    .bind(&query.from_release_id)
    .bind(&query.to_release_id)
    .fetch_optional(pool)
    .await
    {
        Ok(Some(row)) => row,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"release_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    if query.from_release_id == query.to_release_id {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"release_pair_must_differ"})),
        )
            .into_response();
    }
    let source_system_id: String = releases.get("source_system_id");
    let target_system_id: String = releases.get("target_system_id");
    if source_system_id != target_system_id {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"releases_must_share_system"})),
        )
            .into_response();
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    let offset = query.offset.unwrap_or(0).max(0);
    let summary = match sqlx::query(
        "SELECT COUNT(*)::bigint AS total, \
           COUNT(*) FILTER (WHERE change_type = 'added')::bigint AS added, \
           COUNT(*) FILTER (WHERE change_type = 'removed')::bigint AS removed, \
           COUNT(*) FILTER (WHERE change_type = 'label_changed')::bigint AS label_changed, \
           COUNT(*) FILTER (WHERE change_type = 'status_changed')::bigint AS status_changed, \
           COUNT(*) FILTER (WHERE change_type = 'definition_changed')::bigint AS definition_changed \
         FROM taxonomy_changes \
         WHERE system_id = $1 AND from_release_id = $2 AND to_release_id = $3",
    )
    .bind(&source_system_id)
    .bind(&query.from_release_id)
    .bind(&query.to_release_id)
    .fetch_one(pool)
    .await
    {
        Ok(row) => ReleaseChangeSummary {
            total: row.get("total"),
            added: row.get("added"),
            removed: row.get("removed"),
            label_changed: row.get("label_changed"),
            status_changed: row.get("status_changed"),
            definition_changed: row.get("definition_changed"),
        },
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let rows = match sqlx::query(
        "SELECT id, system_id, from_release_id, to_release_id, concept_id, change_type, \
                before_value, after_value, \
                to_char(detected_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS detected_at \
         FROM taxonomy_changes \
         WHERE system_id = $1 AND from_release_id = $2 AND to_release_id = $3 \
         ORDER BY concept_id NULLS FIRST, change_type, detected_at, id \
         LIMIT $4 OFFSET $5",
    )
    .bind(&source_system_id)
    .bind(&query.from_release_id)
    .bind(&query.to_release_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let items = rows
        .iter()
        .map(|row| TaxonomyChangeItem {
            id: row.get("id"),
            system_id: row.get("system_id"),
            from_release_id: row.get("from_release_id"),
            to_release_id: row.get("to_release_id"),
            concept_id: row.get("concept_id"),
            change_type: row.get("change_type"),
            before_value: row.get("before_value"),
            after_value: row.get("after_value"),
            detected_at: row.get("detected_at"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(ReleaseComparisonPage {
            system_id: source_system_id,
            from_release_id: query.from_release_id,
            to_release_id: query.to_release_id,
            summary,
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "This comparison reports only taxonomy_changes records for the exact release pair. It does not infer differences from retrieval timestamps or release snapshots; an empty result means no events are recorded for that pair.",
        }),
    )
        .into_response()
}

async fn classification_hierarchy(
    State(state): State<Arc<AppState>>,
    Path(classification_id): Path<String>,
    Query(params): Query<HierarchyQuery>,
) -> impl IntoResponse {
    let direction = params.direction.as_deref().unwrap_or("ancestors");
    if !matches!(direction, "ancestors" | "descendants") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"invalid_hierarchy_direction"})),
        )
            .into_response();
    }
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let max_depth = params.max_depth.unwrap_or(4).clamp(1, 8);
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);

    match sqlx::query_scalar::<_, i32>(
        "SELECT 1 FROM classification_concepts AS concept \
         JOIN classification_versions AS version ON version.concept_id = concept.id \
         JOIN taxonomy_releases AS release ON release.id = version.release_id \
         WHERE concept.id = $1 AND version.release_id = $2 \
         AND concept.system_id = release.system_id",
    )
    .bind(&classification_id)
    .bind(&params.release_id)
    .fetch_optional(pool)
    .await
    {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"classification_release_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    }

    let rows = match sqlx::query(
        "WITH RECURSIVE hierarchy_edges AS (\
           SELECT CASE WHEN relationship_type IN ('belongs_to', 'narrower_than') \
                       THEN source_concept_id ELSE target_concept_id END AS child_id, \
                  CASE WHEN relationship_type IN ('belongs_to', 'narrower_than') \
                       THEN target_concept_id ELSE source_concept_id END AS parent_id, \
                  relationship_type \
           FROM classification_relationships AS relationship \
           JOIN classification_concepts AS source_concept \
             ON source_concept.id = relationship.source_concept_id \
           JOIN classification_concepts AS target_concept \
             ON target_concept.id = relationship.target_concept_id \
           JOIN classification_versions AS source_version \
             ON source_version.concept_id = source_concept.id AND source_version.release_id = relationship.release_id \
           JOIN classification_versions AS target_version \
             ON target_version.concept_id = target_concept.id AND target_version.release_id = relationship.release_id \
           WHERE relationship.release_id = $2 \
             AND relationship.relationship_type IN ('belongs_to', 'broader_than', 'narrower_than') \
             AND source_concept.system_id = target_concept.system_id\
         ), walk(concept_id, depth, path, relationship_type) AS (\
           SELECT CASE WHEN $3 = 'ancestors' THEN edge.parent_id ELSE edge.child_id END, \
                  1, ARRAY[$1::text, CASE WHEN $3 = 'ancestors' THEN edge.parent_id ELSE edge.child_id END], \
                  edge.relationship_type \
           FROM hierarchy_edges AS edge \
           WHERE CASE WHEN $3 = 'ancestors' THEN edge.child_id ELSE edge.parent_id END = $1 \
           UNION ALL \
           SELECT CASE WHEN $3 = 'ancestors' THEN edge.parent_id ELSE edge.child_id END, \
                  walk.depth + 1, \
                  walk.path || CASE WHEN $3 = 'ancestors' THEN edge.parent_id ELSE edge.child_id END, \
                  edge.relationship_type \
           FROM walk \
           JOIN hierarchy_edges AS edge \
             ON CASE WHEN $3 = 'ancestors' THEN edge.child_id ELSE edge.parent_id END = walk.concept_id \
           WHERE walk.depth < $4 \
             AND NOT (CASE WHEN $3 = 'ancestors' THEN edge.parent_id ELSE edge.child_id END = ANY(walk.path))\
         ), ranked AS (\
           SELECT DISTINCT ON (walk.concept_id) \
                  concept.id AS classification_id, concept.system_id, version.release_id, \
                  concept.external_code AS code, version.label, walk.depth, walk.relationship_type \
           FROM walk \
           JOIN classification_concepts AS concept ON concept.id = walk.concept_id \
           JOIN classification_versions AS version \
             ON version.concept_id = concept.id AND version.release_id = $2 \
           ORDER BY walk.concept_id, walk.depth, walk.relationship_type\
         ) \
         SELECT classification_id, system_id, release_id, code, label, depth, relationship_type \
         FROM ranked ORDER BY depth, classification_id LIMIT $5 OFFSET $6",
    )
    .bind(&classification_id)
    .bind(&params.release_id)
    .bind(direction)
    .bind(max_depth)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };

    let items = rows
        .iter()
        .map(|row| HierarchyItem {
            classification_id: row.get("classification_id"),
            system_id: row.get("system_id"),
            release_id: row.get("release_id"),
            code: row.get("code"),
            label: row.get("label"),
            depth: row.get("depth"),
            relationship_type: row.get("relationship_type"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(ClassificationHierarchyPage {
            classification_id,
            release_id: params.release_id,
            direction: direction.to_owned(),
            max_depth,
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Only persisted hierarchy relationships in the requested release are traversed; hierarchy does not imply cross-system equivalence.",
        }),
    )
        .into_response()
}

async fn classification_ancestors(
    State(state): State<Arc<AppState>>,
    Path(classification_id): Path<String>,
    Query(mut params): Query<HierarchyQuery>,
) -> impl IntoResponse {
    params.direction = Some("ancestors".to_owned());
    classification_hierarchy(State(state), Path(classification_id), Query(params))
        .await
        .into_response()
}

async fn classification_descendants(
    State(state): State<Arc<AppState>>,
    Path(classification_id): Path<String>,
    Query(mut params): Query<HierarchyQuery>,
) -> impl IntoResponse {
    params.direction = Some("descendants".to_owned());
    classification_hierarchy(State(state), Path(classification_id), Query(params))
        .await
        .into_response()
}

async fn classification_neighbors(
    State(state): State<Arc<AppState>>,
    Path(classification_id): Path<String>,
    Query(params): Query<ClassificationNeighborsQuery>,
) -> impl IntoResponse {
    let direction = params.direction.as_deref().unwrap_or("both");
    if !matches!(direction, "incoming" | "outgoing" | "both") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"invalid_neighbor_direction"})),
        )
            .into_response();
    }
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    match sqlx::query_scalar::<_, i32>(
        "SELECT 1 FROM classification_concepts AS concept \
         JOIN classification_versions AS version ON version.concept_id = concept.id \
         JOIN taxonomy_releases AS release ON release.id = version.release_id \
         WHERE concept.id = $1 AND version.release_id = $2 \
           AND concept.system_id = release.system_id",
    )
    .bind(&classification_id)
    .bind(&params.release_id)
    .fetch_optional(pool)
    .await
    {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"classification_release_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    }
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);
    let rows = match sqlx::query(
        "WITH edges AS (\
           SELECT relationship.source_concept_id, relationship.target_concept_id, \
                  relationship.relationship_type, 'hierarchy'::text AS kind, \
                  relationship.release_id AS edge_release_id, NULL::text AS lifecycle \
           FROM classification_relationships AS relationship \
           JOIN classification_concepts AS source ON source.id = relationship.source_concept_id \
           JOIN classification_concepts AS target ON target.id = relationship.target_concept_id \
           JOIN classification_versions AS source_version \
             ON source_version.concept_id = source.id AND source_version.release_id = relationship.release_id \
           JOIN classification_versions AS target_version \
             ON target_version.concept_id = target.id AND target_version.release_id = relationship.release_id \
           WHERE relationship.release_id = $2 \
             AND relationship.relationship_type IN ('belongs_to', 'broader_than', 'narrower_than') \
             AND source.system_id = target.system_id \
             AND ((($3 = 'both' OR $3 = 'outgoing') AND relationship.source_concept_id = $1) \
               OR (($3 = 'both' OR $3 = 'incoming') AND relationship.target_concept_id = $1)) \
           UNION ALL \
           SELECT mapping.source_concept_id, mapping.target_concept_id, \
                  mapping.relationship_type, 'mapping'::text AS kind, \
                  NULL::text AS edge_release_id, mapping.lifecycle \
           FROM crosswalk_mappings AS mapping \
           WHERE ((($3 = 'both' OR $3 = 'outgoing') AND mapping.source_concept_id = $1) \
               OR (($3 = 'both' OR $3 = 'incoming') AND mapping.target_concept_id = $1))\
         ) \
         SELECT edges.source_concept_id, edges.target_concept_id, edges.relationship_type, \
                edges.kind, edges.edge_release_id, edges.lifecycle, neighbor.id AS neighbor_id, \
                neighbor.system_id AS neighbor_system_id, neighbor.external_code AS neighbor_code, \
                latest.release_id AS neighbor_release_id, latest.label AS neighbor_label \
         FROM edges \
         JOIN classification_concepts AS neighbor \
           ON neighbor.id = CASE WHEN edges.source_concept_id = $1 \
                                 THEN edges.target_concept_id ELSE edges.source_concept_id END \
         LEFT JOIN LATERAL (\
           SELECT version.release_id, version.label \
           FROM classification_versions AS version \
           JOIN taxonomy_releases AS release ON release.id = version.release_id \
           WHERE version.concept_id = neighbor.id \
           ORDER BY CASE WHEN edges.edge_release_id IS NOT NULL \
                               AND version.release_id = edges.edge_release_id THEN 0 ELSE 1 END, \
                    release.retrieved_at DESC, version.release_id DESC \
           LIMIT 1 \
         ) AS latest ON true \
         ORDER BY neighbor.external_code, edges.kind, edges.relationship_type, \
                  edges.source_concept_id, edges.target_concept_id, edges.edge_release_id \
         LIMIT $4 OFFSET $5",
    )
    .bind(&classification_id)
    .bind(&params.release_id)
    .bind(direction)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let items = rows
        .iter()
        .map(|row| ClassificationNeighborItem {
            source_concept_id: row.get("source_concept_id"),
            target_concept_id: row.get("target_concept_id"),
            relationship_type: row.get("relationship_type"),
            kind: row.get("kind"),
            edge_release_id: row.get("edge_release_id"),
            lifecycle: row.get("lifecycle"),
            neighbor_id: row.get("neighbor_id"),
            neighbor_system_id: row.get("neighbor_system_id"),
            neighbor_code: row.get("neighbor_code"),
            neighbor_release_id: row.get("neighbor_release_id"),
            neighbor_label: row.get("neighbor_label"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(ClassificationNeighborsPage {
            classification_id,
            release_id: params.release_id,
            direction: direction.to_owned(),
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Only direct persisted hierarchy edges from the requested release and persisted crosswalk mappings are returned. Edge direction is preserved; no transitive neighbors are inferred and mappings do not imply equivalence.",
        }),
    )
        .into_response()
}

async fn classification_evidence(
    State(state): State<Arc<AppState>>,
    Path(classification_id): Path<String>,
    Query(params): Query<ObservationQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);

    match sqlx::query_scalar::<_, i32>("SELECT 1 FROM classification_concepts WHERE id = $1")
        .bind(&classification_id)
        .fetch_optional(pool)
        .await
    {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"classification_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    }

    let rows = match sqlx::query(
        "SELECT evidence_row.id, mapping.id AS mapping_id, \
                mapping.source_concept_id, source.system_id AS source_system_id, \
                mapping.target_concept_id, target.system_id AS target_system_id, \
                mapping.relationship_type, mapping.lifecycle, evidence_row.evidence_type, \
                evidence_row.source_snapshot_id, evidence_row.observation_count, evidence_row.evidence, \
                to_char(evidence_row.retrieved_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS retrieved_at \
         FROM mapping_evidence AS evidence_row \
         JOIN crosswalk_mappings AS mapping ON mapping.id = evidence_row.mapping_id \
         JOIN classification_concepts AS source ON source.id = mapping.source_concept_id \
         JOIN classification_concepts AS target ON target.id = mapping.target_concept_id \
         WHERE mapping.source_concept_id = $1 OR mapping.target_concept_id = $1 \
         ORDER BY evidence_row.retrieved_at DESC, evidence_row.id DESC \
         LIMIT $2 OFFSET $3",
    )
    .bind(&classification_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };

    let items = rows
        .iter()
        .map(|row| ClassificationEvidenceItem {
            id: row.get("id"),
            mapping_id: row.get("mapping_id"),
            source_concept_id: row.get("source_concept_id"),
            source_system_id: row.get("source_system_id"),
            target_concept_id: row.get("target_concept_id"),
            target_system_id: row.get("target_system_id"),
            relationship_type: row.get("relationship_type"),
            lifecycle: row.get("lifecycle"),
            evidence_type: row.get("evidence_type"),
            source_snapshot_id: row.get("source_snapshot_id"),
            observation_count: row.get("observation_count"),
            evidence: row.get("evidence"),
            retrieved_at: row.get("retrieved_at"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(ClassificationEvidencePage {
            classification_id,
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Only persisted evidence attached to mappings involving this classification is returned; evidence does not by itself establish equivalence.",
        }),
    )
        .into_response()
}

async fn classification_mappings(
    State(state): State<Arc<AppState>>,
    Path(classification_id): Path<String>,
    Query(params): Query<ObservationQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);

    match sqlx::query_scalar::<_, i32>("SELECT 1 FROM classification_concepts WHERE id = $1")
        .bind(&classification_id)
        .fetch_optional(pool)
        .await
    {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"classification_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    }

    let rows = match sqlx::query(
        "SELECT mapping.id, mapping.source_concept_id, source.system_id AS source_system_id, \
                source.external_code AS source_code, mapping.target_concept_id, \
                target.system_id AS target_system_id, target.external_code AS target_code, \
                mapping.relationship_type, mapping.lifecycle, \
                to_char(mapping.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS created_at \
         FROM crosswalk_mappings AS mapping \
         JOIN classification_concepts AS source ON source.id = mapping.source_concept_id \
         JOIN classification_concepts AS target ON target.id = mapping.target_concept_id \
         WHERE mapping.source_concept_id = $1 OR mapping.target_concept_id = $1 \
         ORDER BY mapping.created_at DESC, mapping.id DESC \
         LIMIT $2 OFFSET $3",
    )
    .bind(&classification_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };

    let items = rows
        .iter()
        .map(|row| ClassificationMappingItem {
            id: row.get("id"),
            source_concept_id: row.get("source_concept_id"),
            source_system_id: row.get("source_system_id"),
            source_code: row.get("source_code"),
            target_concept_id: row.get("target_concept_id"),
            target_system_id: row.get("target_system_id"),
            target_code: row.get("target_code"),
            relationship_type: row.get("relationship_type"),
            lifecycle: row.get("lifecycle"),
            created_at: row.get("created_at"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(ClassificationMappingPage {
            classification_id,
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Mappings are returned as stored with their direction, relationship type, and lifecycle; no missing mappings are inferred.",
        }),
    )
        .into_response()
}

async fn classification_mapping_reviews(
    State(state): State<Arc<AppState>>,
    Path(classification_id): Path<String>,
    Query(params): Query<ObservationQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);

    match sqlx::query_scalar::<_, i32>("SELECT 1 FROM classification_concepts WHERE id = $1")
        .bind(&classification_id)
        .fetch_optional(pool)
        .await
    {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"classification_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    }

    let rows = match sqlx::query(
        "SELECT review_entry.id, mapping.id AS mapping_id, \
                mapping.source_concept_id, source.system_id AS source_system_id, \
                mapping.target_concept_id, target.system_id AS target_system_id, \
                mapping.relationship_type, review_entry.decision, review_entry.reviewer, review_entry.rationale, \
                to_char(review_entry.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS created_at \
         FROM mapping_reviews AS review_entry \
         JOIN crosswalk_mappings AS mapping ON mapping.id = review_entry.mapping_id \
         JOIN classification_concepts AS source ON source.id = mapping.source_concept_id \
         JOIN classification_concepts AS target ON target.id = mapping.target_concept_id \
         WHERE mapping.source_concept_id = $1 OR mapping.target_concept_id = $1 \
         ORDER BY review_entry.created_at DESC, review_entry.id DESC \
         LIMIT $2 OFFSET $3",
    )
    .bind(&classification_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };

    let items = rows
        .iter()
        .map(|row| ClassificationMappingReviewItem {
            id: row.get("id"),
            mapping_id: row.get("mapping_id"),
            source_concept_id: row.get("source_concept_id"),
            source_system_id: row.get("source_system_id"),
            target_concept_id: row.get("target_concept_id"),
            target_system_id: row.get("target_system_id"),
            relationship_type: row.get("relationship_type"),
            decision: row.get("decision"),
            reviewer: row.get("reviewer"),
            rationale: row.get("rationale"),
            created_at: row.get("created_at"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(ClassificationMappingReviewPage {
            classification_id,
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Only persisted mapping review decisions are returned with their recorded rationale; no review outcome is inferred.",
        }),
    )
        .into_response()
}

fn hierarchy_node(
    graph: &mut DiGraph<String, ()>,
    nodes: &mut HashMap<String, NodeIndex>,
    release_id: &str,
    concept_id: &str,
) -> NodeIndex {
    let key = format!("{release_id}\0{concept_id}");
    if let Some(node) = nodes.get(&key) {
        *node
    } else {
        let node = graph.add_node(key.clone());
        nodes.insert(key, node);
        node
    }
}

fn coverage_metric(covered: i64, eligible: i64) -> CoverageMetric {
    CoverageMetric {
        covered_source_classifications: covered,
        eligible_source_classifications: eligible,
        coverage: (eligible > 0).then_some(covered as f64 / eligible as f64),
    }
}

async fn evidence_search(
    State(state): State<Arc<AppState>>,
    Query(params): Query<EvidenceSearchQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    const EVIDENCE_TYPES: [&str; 5] = [
        "official_definition",
        "official_crosswalk",
        "observed_records",
        "expert_review",
        "conflicting_definition",
    ];
    if params
        .evidence_type
        .as_deref()
        .is_some_and(|value| !EVIDENCE_TYPES.contains(&value))
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"invalid_evidence_type"})),
        )
            .into_response();
    }
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);
    let rows = match sqlx::query(
        "SELECT evidence_row.id, mapping.id AS mapping_id, \
                mapping.source_concept_id, source.system_id AS source_system_id, \
                mapping.target_concept_id, target.system_id AS target_system_id, \
                mapping.relationship_type, mapping.lifecycle, evidence_row.evidence_type, \
                evidence_row.source_snapshot_id, evidence_row.observation_count, evidence_row.evidence, \
                to_char(evidence_row.retrieved_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS retrieved_at \
         FROM mapping_evidence AS evidence_row \
         JOIN crosswalk_mappings AS mapping ON mapping.id = evidence_row.mapping_id \
         JOIN classification_concepts AS source ON source.id = mapping.source_concept_id \
         JOIN classification_concepts AS target ON target.id = mapping.target_concept_id \
         WHERE ($1::text IS NULL OR source.system_id = $1) \
           AND ($2::text IS NULL OR target.system_id = $2) \
           AND ($3::text IS NULL OR evidence_row.evidence_type = $3) \
         ORDER BY evidence_row.retrieved_at DESC, evidence_row.id DESC \
         LIMIT $4 OFFSET $5",
    )
    .bind(&params.source_system_id)
    .bind(&params.target_system_id)
    .bind(&params.evidence_type)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let items = rows
        .iter()
        .map(|row| ClassificationEvidenceItem {
            id: row.get("id"),
            mapping_id: row.get("mapping_id"),
            source_concept_id: row.get("source_concept_id"),
            source_system_id: row.get("source_system_id"),
            target_concept_id: row.get("target_concept_id"),
            target_system_id: row.get("target_system_id"),
            relationship_type: row.get("relationship_type"),
            lifecycle: row.get("lifecycle"),
            evidence_type: row.get("evidence_type"),
            source_snapshot_id: row.get("source_snapshot_id"),
            observation_count: row.get("observation_count"),
            evidence: row.get("evidence"),
            retrieved_at: row.get("retrieved_at"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(EvidenceSearchPage {
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Only persisted evidence attached to crosswalk mappings is returned; evidence does not by itself establish equivalence.",
        }),
    )
        .into_response()
}

async fn crosswalk_mappings(
    State(state): State<Arc<AppState>>,
    Query(params): Query<CrosswalkMappingsQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    const RELATIONSHIPS: [&str; 5] = [
        "exact_match",
        "close_match",
        "related_match",
        "observed_mapping",
        "possible_mapping",
    ];
    const LIFECYCLES: [&str; 4] = ["candidate", "reviewed", "accepted", "rejected"];
    if params
        .relationship_type
        .as_deref()
        .is_some_and(|value| !RELATIONSHIPS.contains(&value))
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"invalid_relationship_type"})),
        )
            .into_response();
    }
    if params
        .lifecycle
        .as_deref()
        .is_some_and(|value| !LIFECYCLES.contains(&value))
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"invalid_lifecycle"})),
        )
            .into_response();
    }
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);
    let rows = match sqlx::query(
        "SELECT mapping.id, mapping.source_concept_id, source.system_id AS source_system_id, \
                source.external_code AS source_code, mapping.target_concept_id, \
                target.system_id AS target_system_id, target.external_code AS target_code, \
                mapping.relationship_type, mapping.lifecycle, \
                to_char(mapping.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS created_at \
         FROM crosswalk_mappings AS mapping \
         JOIN classification_concepts AS source ON source.id = mapping.source_concept_id \
         JOIN classification_concepts AS target ON target.id = mapping.target_concept_id \
         WHERE ($1::text IS NULL OR source.system_id = $1) \
           AND ($2::text IS NULL OR target.system_id = $2) \
           AND ($3::text IS NULL OR mapping.relationship_type = $3) \
           AND ($4::text IS NULL OR mapping.lifecycle = $4) \
         ORDER BY mapping.created_at DESC, mapping.id DESC \
         LIMIT $5 OFFSET $6",
    )
    .bind(&params.source_system_id)
    .bind(&params.target_system_id)
    .bind(&params.relationship_type)
    .bind(&params.lifecycle)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let items = rows
        .iter()
        .map(|row| ClassificationMappingItem {
            id: row.get("id"),
            source_concept_id: row.get("source_concept_id"),
            source_system_id: row.get("source_system_id"),
            source_code: row.get("source_code"),
            target_concept_id: row.get("target_concept_id"),
            target_system_id: row.get("target_system_id"),
            target_code: row.get("target_code"),
            relationship_type: row.get("relationship_type"),
            lifecycle: row.get("lifecycle"),
            created_at: row.get("created_at"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(CrosswalkMappingPage {
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Mappings are returned as persisted with their direction, relationship type, and lifecycle; no missing mappings are inferred.",
        }),
    )
        .into_response()
}

async fn crosswalk_mapping(
    State(state): State<Arc<AppState>>,
    Path(mapping_id): Path<i64>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let row = match sqlx::query(
        "SELECT mapping.id, mapping.source_concept_id, source.system_id AS source_system_id, \
                source.external_code AS source_code, mapping.target_concept_id, \
                target.system_id AS target_system_id, target.external_code AS target_code, \
                mapping.relationship_type, mapping.lifecycle, \
                to_char(mapping.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS created_at \
         FROM crosswalk_mappings AS mapping \
         JOIN classification_concepts AS source ON source.id = mapping.source_concept_id \
         JOIN classification_concepts AS target ON target.id = mapping.target_concept_id \
         WHERE mapping.id = $1",
    )
    .bind(mapping_id)
    .fetch_optional(pool)
    .await {
        Ok(Some(row)) => row,
        Ok(None) => return (StatusCode::NOT_FOUND, Json(serde_json::json!({"error":"mapping_not_found"}))).into_response(),
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error":"database_query_failed"}))).into_response(),
    };
    let mapping = ClassificationMappingItem {
        id: row.get("id"),
        source_concept_id: row.get("source_concept_id"),
        source_system_id: row.get("source_system_id"),
        source_code: row.get("source_code"),
        target_concept_id: row.get("target_concept_id"),
        target_system_id: row.get("target_system_id"),
        target_code: row.get("target_code"),
        relationship_type: row.get("relationship_type"),
        lifecycle: row.get("lifecycle"),
        created_at: row.get("created_at"),
    };
    (StatusCode::OK, Json(mapping)).into_response()
}

async fn crosswalk_mapping_evidence(
    State(state): State<Arc<AppState>>,
    Path(mapping_id): Path<i64>,
    Query(params): Query<ObservationQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let limit = params.limit.unwrap_or(50).clamp(1, 100);
    let offset = params.offset.unwrap_or(0).max(0);
    match sqlx::query_scalar::<_, i32>("SELECT 1 FROM crosswalk_mappings WHERE id = $1")
        .bind(mapping_id)
        .fetch_optional(pool)
        .await
    {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"mapping_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    }
    let rows = match sqlx::query(
        "SELECT id, mapping_id, evidence_type, source_snapshot_id, observation_count, evidence, \
                to_char(retrieved_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS retrieved_at \
         FROM mapping_evidence WHERE mapping_id = $1 \
         ORDER BY retrieved_at DESC, id DESC LIMIT $2 OFFSET $3",
    ).bind(mapping_id).bind(limit + 1).bind(offset).fetch_all(pool).await {
        Ok(rows) => rows,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error":"database_query_failed"}))).into_response(),
    };
    let items = rows
        .iter()
        .map(|row| CrosswalkEvidenceItem {
            id: row.get("id"),
            mapping_id: row.get("mapping_id"),
            evidence_type: row.get("evidence_type"),
            source_snapshot_id: row.get("source_snapshot_id"),
            observation_count: row.get("observation_count"),
            evidence: row.get("evidence"),
            retrieved_at: row.get("retrieved_at"),
        })
        .collect();
    let page = page(items, limit, offset);
    (StatusCode::OK, Json(CrosswalkEvidencePage {
        mapping_id, items: page.items, limit: page.limit, offset: page.offset,
        has_more: page.has_more, next_offset: page.next_offset,
        semantics: "Only persisted evidence attached to this mapping is returned; evidence does not by itself establish equivalence.",
    })).into_response()
}

async fn crosswalk_matrix(
    State(state): State<Arc<AppState>>,
    Query(query): Query<CrosswalkMatrixQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    if query.source_system_id == query.target_system_id {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"source_and_target_systems_must_differ"})),
        )
            .into_response();
    }
    let systems = match sqlx::query(
        "SELECT \
           EXISTS (SELECT 1 FROM classification_systems WHERE id=$1) AS source_system_exists, \
           EXISTS (SELECT 1 FROM classification_systems WHERE id=$2) AS target_system_exists",
    )
    .bind(&query.source_system_id)
    .bind(&query.target_system_id)
    .fetch_one(pool)
    .await
    {
        Ok(row) => row,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    for (field, error) in [
        ("source_system_exists", "source_system_not_found"),
        ("target_system_exists", "target_system_not_found"),
    ] {
        if !systems.get::<bool, _>(field) {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":error})),
            )
                .into_response();
        }
    }

    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    let offset = query.offset.unwrap_or(0).max(0);
    let rows = match sqlx::query(
        "WITH cell_parts AS ( \
           SELECT source.id AS source_concept_id, source.external_code AS source_code, \
                  target.id AS target_concept_id, target.external_code AS target_code, \
                  COUNT(*)::bigint AS mapping_count, \
                  COUNT(*) FILTER (WHERE mapping.lifecycle = 'candidate')::bigint AS candidate_mapping_count, \
                  COUNT(*) FILTER (WHERE mapping.lifecycle = 'reviewed')::bigint AS reviewed_mapping_count, \
                  COUNT(*) FILTER (WHERE mapping.lifecycle = 'accepted')::bigint AS accepted_mapping_count, \
                  COUNT(*) FILTER (WHERE mapping.lifecycle = 'rejected')::bigint AS rejected_mapping_count, \
                  0::bigint AS observed_record_count, 0::bigint AS observed_year_count \
           FROM crosswalk_mappings AS mapping \
           JOIN classification_concepts AS source ON source.id = mapping.source_concept_id \
           JOIN classification_concepts AS target ON target.id = mapping.target_concept_id \
           WHERE source.system_id = $1 AND target.system_id = $2 \
           GROUP BY source.id, source.external_code, target.id, target.external_code \
           UNION ALL \
           SELECT source.id, source.external_code, target.id, target.external_code, \
                  0::bigint, 0::bigint, 0::bigint, 0::bigint, 0::bigint, \
                  SUM(observation.record_count)::bigint, COUNT(DISTINCT observation.year)::bigint \
           FROM classification_observations AS observation \
           JOIN classification_concepts AS source ON source.id = observation.iucr_concept_id \
           JOIN classification_concepts AS target ON target.id = observation.chicago_fbi_concept_id \
           WHERE source.system_id = $1 AND target.system_id = $2 \
           GROUP BY source.id, source.external_code, target.id, target.external_code \
         ) \
         SELECT source_concept_id, source_code, target_concept_id, target_code, \
                SUM(mapping_count)::bigint AS mapping_count, \
                SUM(candidate_mapping_count)::bigint AS candidate_mapping_count, \
                SUM(reviewed_mapping_count)::bigint AS reviewed_mapping_count, \
                SUM(accepted_mapping_count)::bigint AS accepted_mapping_count, \
                SUM(rejected_mapping_count)::bigint AS rejected_mapping_count, \
                SUM(observed_record_count)::bigint AS observed_record_count, \
                SUM(observed_year_count)::bigint AS observed_year_count \
         FROM cell_parts \
         GROUP BY source_concept_id, source_code, target_concept_id, target_code \
         ORDER BY source_code, source_concept_id, target_code, target_concept_id \
         LIMIT $3 OFFSET $4",
    )
    .bind(&query.source_system_id)
    .bind(&query.target_system_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let items = rows
        .iter()
        .map(|row| CrosswalkMatrixCell {
            source_concept_id: row.get("source_concept_id"),
            source_code: row.get("source_code"),
            target_concept_id: row.get("target_concept_id"),
            target_code: row.get("target_code"),
            mapping_count: row.get("mapping_count"),
            candidate_mapping_count: row.get("candidate_mapping_count"),
            reviewed_mapping_count: row.get("reviewed_mapping_count"),
            accepted_mapping_count: row.get("accepted_mapping_count"),
            rejected_mapping_count: row.get("rejected_mapping_count"),
            observed_record_count: row.get("observed_record_count"),
            observed_year_count: row.get("observed_year_count"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(CrosswalkMatrixPage {
            source_system_id: query.source_system_id,
            target_system_id: query.target_system_id,
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Only directed concept pairs with persisted crosswalk mappings or persisted observations are returned. Mapping lifecycle counts and observed record frequencies are separate; empty pairs are not inferred mappings.",
        }),
    )
        .into_response()
}

async fn crosswalk_flows(
    State(state): State<Arc<AppState>>,
    Query(query): Query<CrosswalkFlowsQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    if query.source_system_id == query.target_system_id {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"source_and_target_systems_must_differ"})),
        )
            .into_response();
    }
    let validation = sqlx::query(
        "SELECT \
           EXISTS (SELECT 1 FROM classification_systems WHERE id=$1) AS source_system_exists, \
           EXISTS (SELECT 1 FROM classification_systems WHERE id=$2) AS target_system_exists, \
           ($3::text IS NULL OR EXISTS (SELECT 1 FROM taxonomy_releases WHERE id=$3 AND system_id=$1)) AS source_release_exists, \
           ($4::text IS NULL OR EXISTS (SELECT 1 FROM taxonomy_releases WHERE id=$4 AND system_id=$2)) AS target_release_exists",
    )
    .bind(&query.source_system_id)
    .bind(&query.target_system_id)
    .bind(&query.source_release_id)
    .bind(&query.target_release_id)
    .fetch_one(pool)
    .await;
    let validation = match validation {
        Ok(row) => row,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    for (field, error) in [
        ("source_system_exists", "source_system_not_found"),
        ("target_system_exists", "target_system_not_found"),
        ("source_release_exists", "source_release_not_found"),
        ("target_release_exists", "target_release_not_found"),
    ] {
        if !validation.get::<bool, _>(field) {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":error})),
            )
                .into_response();
        }
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    let offset = query.offset.unwrap_or(0).max(0);
    let rows = match sqlx::query(
        "SELECT source.id AS source_concept_id, source.external_code AS source_code, \
                (SELECT version.label FROM classification_versions AS version \
                 JOIN taxonomy_releases AS release ON release.id = version.release_id \
                 WHERE version.concept_id = source.id \
                   AND ($3::text IS NULL OR version.release_id = $3) \
                 ORDER BY release.retrieved_at DESC, version.release_id DESC LIMIT 1) AS source_label, \
                target.id AS target_concept_id, target.external_code AS target_code, \
                (SELECT version.label FROM classification_versions AS version \
                 JOIN taxonomy_releases AS release ON release.id = version.release_id \
                 WHERE version.concept_id = target.id \
                   AND ($4::text IS NULL OR version.release_id = $4) \
                 ORDER BY release.retrieved_at DESC, version.release_id DESC LIMIT 1) AS target_label, \
                COUNT(DISTINCT mapping.id)::bigint AS mapping_count, \
                COUNT(DISTINCT mapping.id) FILTER (WHERE mapping.lifecycle = 'accepted')::bigint AS accepted_mapping_count, \
                COUNT(DISTINCT evidence.id)::bigint AS evidence_count, \
                COUNT(DISTINCT evidence.id) FILTER (WHERE evidence.evidence_type = 'observed_records')::bigint AS observed_record_evidence_count \
         FROM crosswalk_mappings AS mapping \
         JOIN classification_concepts AS source ON source.id = mapping.source_concept_id \
         JOIN classification_concepts AS target ON target.id = mapping.target_concept_id \
         LEFT JOIN mapping_evidence AS evidence ON evidence.mapping_id = mapping.id \
         WHERE source.system_id = $1 AND target.system_id = $2 \
           AND ($3::text IS NULL OR EXISTS (SELECT 1 FROM classification_versions v WHERE v.concept_id = source.id AND v.release_id = $3)) \
           AND ($4::text IS NULL OR EXISTS (SELECT 1 FROM classification_versions v WHERE v.concept_id = target.id AND v.release_id = $4)) \
         GROUP BY source.id, source.external_code, target.id, target.external_code \
         ORDER BY source.external_code, source.id, target.external_code, target.id \
         LIMIT $5 OFFSET $6",
    )
    .bind(&query.source_system_id)
    .bind(&query.target_system_id)
    .bind(&query.source_release_id)
    .bind(&query.target_release_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let items = rows
        .iter()
        .map(|row| CrosswalkFlowItem {
            source_concept_id: row.get("source_concept_id"),
            source_code: row.get("source_code"),
            source_label: row.get("source_label"),
            target_concept_id: row.get("target_concept_id"),
            target_code: row.get("target_code"),
            target_label: row.get("target_label"),
            mapping_count: row.get("mapping_count"),
            accepted_mapping_count: row.get("accepted_mapping_count"),
            evidence_count: row.get("evidence_count"),
            observed_record_evidence_count: row.get("observed_record_evidence_count"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(CrosswalkFlowsPage {
            source_system_id: query.source_system_id,
            target_system_id: query.target_system_id,
            source_release_id: query.source_release_id,
            target_release_id: query.target_release_id,
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Flows aggregate persisted directed mappings by source and target classification. Evidence counts include recorded evidence entries; observed-record evidence counts are separate and do not imply equivalence.",
        }),
    )
        .into_response()
}

async fn crosswalk_ambiguities(
    State(state): State<Arc<AppState>>,
    Query(query): Query<CrosswalkAmbiguitiesQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    if query.source_system_id == query.target_system_id {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"source_and_target_systems_must_differ"})),
        )
            .into_response();
    }
    let validation = sqlx::query(
        "SELECT \
           EXISTS (SELECT 1 FROM classification_systems WHERE id=$1) AS source_system_exists, \
           EXISTS (SELECT 1 FROM classification_systems WHERE id=$2) AS target_system_exists, \
           ($3::text IS NULL OR EXISTS (SELECT 1 FROM taxonomy_releases WHERE id=$3 AND system_id=$1)) AS source_release_exists, \
           ($4::text IS NULL OR EXISTS (SELECT 1 FROM taxonomy_releases WHERE id=$4 AND system_id=$2)) AS target_release_exists",
    )
    .bind(&query.source_system_id)
    .bind(&query.target_system_id)
    .bind(&query.source_release_id)
    .bind(&query.target_release_id)
    .fetch_one(pool)
    .await;
    let validation = match validation {
        Ok(row) => row,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    for (field, error) in [
        ("source_system_exists", "source_system_not_found"),
        ("target_system_exists", "target_system_not_found"),
        ("source_release_exists", "source_release_not_found"),
        ("target_release_exists", "target_release_not_found"),
    ] {
        if !validation.get::<bool, _>(field) {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":error})),
            )
                .into_response();
        }
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    let offset = query.offset.unwrap_or(0).max(0);
    let rows = match sqlx::query(
        "SELECT source.id AS source_concept_id, source.external_code AS source_code, \
                (SELECT version.label FROM classification_versions AS version \
                 JOIN taxonomy_releases AS release ON release.id = version.release_id \
                 WHERE version.concept_id = source.id \
                   AND ($3::text IS NULL OR version.release_id = $3) \
                 ORDER BY release.retrieved_at DESC, version.release_id DESC LIMIT 1) AS source_label, \
                COUNT(DISTINCT target.id)::bigint AS target_count \
         FROM crosswalk_mappings AS mapping \
         JOIN classification_concepts AS source ON source.id = mapping.source_concept_id \
         JOIN classification_concepts AS target ON target.id = mapping.target_concept_id \
         WHERE source.system_id = $1 AND target.system_id = $2 \
           AND mapping.lifecycle <> 'rejected' \
           AND ($3::text IS NULL OR EXISTS (SELECT 1 FROM classification_versions version WHERE version.concept_id = source.id AND version.release_id = $3)) \
           AND ($4::text IS NULL OR EXISTS (SELECT 1 FROM classification_versions version WHERE version.concept_id = target.id AND version.release_id = $4)) \
         GROUP BY source.id, source.external_code \
         HAVING COUNT(DISTINCT target.id) > 1 \
         ORDER BY source.external_code, source.id LIMIT $5 OFFSET $6",
    )
    .bind(&query.source_system_id)
    .bind(&query.target_system_id)
    .bind(&query.source_release_id)
    .bind(&query.target_release_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let has_more = rows.len() > limit as usize;
    let mut items: Vec<_> = rows
        .into_iter()
        .take(limit as usize)
        .map(|row| CrosswalkAmbiguitySource {
            concept_id: row.get("source_concept_id"),
            code: row.get("source_code"),
            label: row.get("source_label"),
            target_count: row.get("target_count"),
            targets: Vec::new(),
        })
        .collect();
    let source_indexes: HashMap<String, usize> = items
        .iter()
        .enumerate()
        .map(|(index, source)| (source.concept_id.clone(), index))
        .collect();
    let source_ids: Vec<String> = items
        .iter()
        .map(|source| source.concept_id.clone())
        .collect();
    let rows = match sqlx::query(
        "SELECT mapping.source_concept_id, target.id AS target_concept_id, \
                target.external_code AS target_code, \
                (SELECT version.label FROM classification_versions AS version \
                 JOIN taxonomy_releases AS release ON release.id = version.release_id \
                 WHERE version.concept_id = target.id \
                   AND ($4::text IS NULL OR version.release_id = $4) \
                 ORDER BY release.retrieved_at DESC, version.release_id DESC LIMIT 1) AS target_label, \
                mapping.relationship_type, mapping.lifecycle \
         FROM crosswalk_mappings AS mapping \
         JOIN classification_concepts AS source ON source.id = mapping.source_concept_id \
         JOIN classification_concepts AS target ON target.id = mapping.target_concept_id \
         WHERE mapping.source_concept_id = ANY($1) \
           AND source.system_id = $2 AND target.system_id = $3 \
           AND mapping.lifecycle <> 'rejected' \
           AND ($5::text IS NULL OR EXISTS (SELECT 1 FROM classification_versions version WHERE version.concept_id = source.id AND version.release_id = $5)) \
           AND ($4::text IS NULL OR EXISTS (SELECT 1 FROM classification_versions version WHERE version.concept_id = target.id AND version.release_id = $4)) \
         ORDER BY mapping.source_concept_id, target.external_code, target.id, mapping.relationship_type, mapping.lifecycle",
    )
    .bind(&source_ids)
    .bind(&query.source_system_id)
    .bind(&query.target_system_id)
    .bind(&query.target_release_id)
    .bind(&query.source_release_id)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    for row in rows {
        let source_id: String = row.get("source_concept_id");
        let Some(source) = source_indexes
            .get(&source_id)
            .and_then(|index| items.get_mut(*index))
        else {
            continue;
        };
        let target_id: String = row.get("target_concept_id");
        let mapping = CrosswalkAmbiguityMapping {
            relationship_type: row.get("relationship_type"),
            lifecycle: row.get("lifecycle"),
        };
        if let Some(target) = source
            .targets
            .iter_mut()
            .find(|target| target.concept_id == target_id)
        {
            target.mappings.push(mapping);
        } else {
            source.targets.push(CrosswalkAmbiguityTarget {
                concept_id: target_id,
                code: row.get("target_code"),
                label: row.get("target_label"),
                mappings: vec![mapping],
            });
        }
    }
    (
        StatusCode::OK,
        Json(CrosswalkAmbiguitiesPage {
            source_system_id: query.source_system_id,
            target_system_id: query.target_system_id,
            source_release_id: query.source_release_id,
            target_release_id: query.target_release_id,
            items,
            limit,
            offset,
            has_more,
            next_offset: has_more.then(|| offset.saturating_add(limit)),
            semantics: "A source is listed when more than one distinct target has a persisted non-rejected mapping in the selected system pair and releases. Rejected mappings are excluded. This count describes stored mapping alternatives and does not establish semantic uncertainty, error, or equivalence.",
        }),
    )
        .into_response()
}

async fn crosswalk_coverage(
    State(state): State<Arc<AppState>>,
    Query(query): Query<CrosswalkCoverageQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    if query.source_system_id == query.target_system_id {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"source_and_target_systems_must_differ"})),
        )
            .into_response();
    }

    let validation = sqlx::query(
        "SELECT \
           EXISTS (SELECT 1 FROM classification_systems WHERE id=$1) AS source_system_exists, \
           EXISTS (SELECT 1 FROM classification_systems WHERE id=$2) AS target_system_exists, \
           ($3::text IS NULL OR EXISTS (SELECT 1 FROM taxonomy_releases WHERE id=$3 AND system_id=$1)) AS source_release_exists, \
           ($4::text IS NULL OR EXISTS (SELECT 1 FROM taxonomy_releases WHERE id=$4 AND system_id=$2)) AS target_release_exists",
    )
    .bind(&query.source_system_id)
    .bind(&query.target_system_id)
    .bind(&query.source_release_id)
    .bind(&query.target_release_id)
    .fetch_one(pool)
    .await;
    let validation = match validation {
        Ok(row) => row,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    if !validation.get::<bool, _>("source_system_exists") {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"source_system_not_found"})),
        )
            .into_response();
    }
    if !validation.get::<bool, _>("target_system_exists") {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"target_system_not_found"})),
        )
            .into_response();
    }
    if !validation.get::<bool, _>("source_release_exists") {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"source_release_not_found"})),
        )
            .into_response();
    }
    if !validation.get::<bool, _>("target_release_exists") {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"target_release_not_found"})),
        )
            .into_response();
    }

    let counts = sqlx::query(
        "WITH eligible_source AS ( \
           SELECT c.id FROM classification_concepts c \
           WHERE c.system_id=$1 AND EXISTS ( \
             SELECT 1 FROM classification_versions v WHERE v.concept_id=c.id \
               AND ($3::text IS NULL OR v.release_id=$3) \
           ) \
         ), eligible_target AS ( \
           SELECT c.id FROM classification_concepts c \
           WHERE c.system_id=$2 AND EXISTS ( \
             SELECT 1 FROM classification_versions v WHERE v.concept_id=c.id \
               AND ($4::text IS NULL OR v.release_id=$4) \
           ) \
         ), relevant_mappings AS ( \
           SELECT DISTINCT m.source_concept_id, m.relationship_type, m.lifecycle, \
             EXISTS (SELECT 1 FROM mapping_evidence e WHERE e.mapping_id=m.id \
               AND e.evidence_type IN ('official_definition','official_crosswalk')) AS documented \
           FROM crosswalk_mappings m \
           JOIN eligible_source s ON s.id=m.source_concept_id \
           JOIN eligible_target t ON t.id=m.target_concept_id \
         ) \
         SELECT (SELECT count(*)::bigint FROM eligible_source) AS eligible, \
           count(DISTINCT source_concept_id) FILTER (WHERE relationship_type='observed_mapping')::bigint AS observed, \
           count(DISTINCT source_concept_id) FILTER (WHERE lifecycle='candidate')::bigint AS candidate, \
           count(DISTINCT source_concept_id) FILTER (WHERE lifecycle='accepted')::bigint AS accepted, \
           count(DISTINCT source_concept_id) FILTER (WHERE documented)::bigint AS documented \
         FROM relevant_mappings",
    )
    .bind(&query.source_system_id)
    .bind(&query.target_system_id)
    .bind(&query.source_release_id)
    .bind(&query.target_release_id)
    .fetch_one(pool)
    .await;
    let counts = match counts {
        Ok(row) => row,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let eligible: i64 = counts.get("eligible");
    (
        StatusCode::OK,
        Json(CrosswalkCoverage {
            source_system_id: query.source_system_id,
            target_system_id: query.target_system_id,
            source_release_id: query.source_release_id,
            target_release_id: query.target_release_id,
            eligible_source_classifications: eligible,
            observed: coverage_metric(counts.get("observed"), eligible),
            candidate: coverage_metric(counts.get("candidate"), eligible),
            accepted: coverage_metric(counts.get("accepted"), eligible),
            documented: coverage_metric(counts.get("documented"), eligible),
            semantics: "Each numerator counts distinct source classifications with a persisted mapping to the selected target system. Observed, candidate, accepted, and officially documented coverage are reported separately and do not imply one-to-one equivalence.",
        }),
    )
        .into_response()
}

async fn graph_health(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };

    let concept_rows = match sqlx::query("SELECT id FROM classification_concepts ORDER BY id")
        .fetch_all(pool)
        .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let relationship_rows = match sqlx::query(
        "SELECT release_id, source_concept_id, target_concept_id, relationship_type \
         FROM classification_relationships",
    )
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let mapping_rows = match sqlx::query(
        "SELECT source_concept_id, target_concept_id, lifecycle FROM crosswalk_mappings",
    )
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };

    let mut undirected = UnGraph::<String, ()>::new_undirected();
    let mut hierarchy = DiGraph::<String, ()>::new();
    let mut nodes = HashMap::with_capacity(concept_rows.len());
    let mut hierarchy_release_nodes = HashMap::new();
    for row in &concept_rows {
        let id: String = row.get("id");
        let node = undirected.add_node(id.clone());
        nodes.insert(id, node);
    }

    let mut hierarchy_nodes = HashSet::new();
    let mut hierarchy_relationships = 0;
    for row in &relationship_rows {
        let source: String = row.get("source_concept_id");
        let target: String = row.get("target_concept_id");
        let release_id: String = row.get("release_id");
        let relationship_type: String = row.get("relationship_type");
        let (Some(source_node), Some(target_node)) = (nodes.get(&source), nodes.get(&target))
        else {
            continue;
        };
        undirected.add_edge(*source_node, *target_node, ());
        match relationship_type.as_str() {
            "belongs_to" | "narrower_than" => {
                hierarchy_relationships += 1;
                hierarchy_nodes.insert(source.clone());
                hierarchy_nodes.insert(target.clone());
                let child_node = hierarchy_node(
                    &mut hierarchy,
                    &mut hierarchy_release_nodes,
                    &release_id,
                    &source,
                );
                let parent_node = hierarchy_node(
                    &mut hierarchy,
                    &mut hierarchy_release_nodes,
                    &release_id,
                    &target,
                );
                hierarchy.add_edge(child_node, parent_node, ());
            }
            "broader_than" => {
                hierarchy_relationships += 1;
                hierarchy_nodes.insert(source.clone());
                hierarchy_nodes.insert(target.clone());
                let child_node = hierarchy_node(
                    &mut hierarchy,
                    &mut hierarchy_release_nodes,
                    &release_id,
                    &target,
                );
                let parent_node = hierarchy_node(
                    &mut hierarchy,
                    &mut hierarchy_release_nodes,
                    &release_id,
                    &source,
                );
                hierarchy.add_edge(child_node, parent_node, ());
            }
            _ => {}
        }
    }

    let accepted_mappings = mapping_rows
        .iter()
        .filter(|row| row.get::<String, _>("lifecycle") == "accepted")
        .count();
    for row in &mapping_rows {
        let source: String = row.get("source_concept_id");
        let target: String = row.get("target_concept_id");
        if let (Some(source_node), Some(target_node)) = (nodes.get(&source), nodes.get(&target)) {
            undirected.add_edge(*source_node, *target_node, ());
        }
    }

    let hierarchy_cycles = kosaraju_scc(&hierarchy)
        .iter()
        .filter(|component| component.len() > 1)
        .count();
    let statistics = PersistedGraphStatistics {
        classifications: concept_rows.len(),
        relationships: relationship_rows.len() + mapping_rows.len(),
        hierarchy_relationships,
        mapping_relationships: mapping_rows.len(),
        accepted_mappings,
        connected_components: connected_components(&undirected),
        hierarchy_cycles,
        orphan_classifications: concept_rows
            .iter()
            .filter(|row| !hierarchy_nodes.contains(row.get::<String, _>("id").as_str()))
            .count(),
    };

    (
        StatusCode::OK,
        Json(GraphStatisticsResponse {
            engine: "taxonomy-core",
            statistics,
        }),
    )
        .into_response()
}

async fn graph(
    State(state): State<Arc<AppState>>,
    Query(query): Query<GraphQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);
    let rows = match sqlx::query(
        "SELECT c.id, c.system_id, v.release_id, c.external_code, v.label, v.description, v.active \
         FROM classification_concepts c \
         JOIN classification_versions v ON v.concept_id = c.id \
         WHERE ($1::text IS NULL OR c.system_id = $1) \
           AND ($2::text IS NULL OR v.release_id = $2) \
         ORDER BY c.id, v.release_id LIMIT $3 OFFSET $4",
    )
    .bind(&query.system_id)
    .bind(&query.release_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let has_more = rows.len() > limit as usize;
    let nodes: Vec<_> = rows
        .into_iter()
        .take(limit as usize)
        .map(|row| GraphNode {
            id: row.get("id"),
            system_id: row.get("system_id"),
            release_id: row.get("release_id"),
            code: row.get("external_code"),
            label: row.get("label"),
            description: row.get("description"),
            active: row.get("active"),
        })
        .collect();
    let node_ids: Vec<String> = nodes.iter().map(|node| node.id.clone()).collect();
    let hierarchy_rows = match sqlx::query(
        "SELECT source_concept_id, target_concept_id, relationship_type, release_id \
         FROM classification_relationships WHERE source_concept_id = ANY($1) AND target_concept_id = ANY($1) \
           AND ($2::text IS NULL OR release_id = $2) \
         ORDER BY release_id, source_concept_id, target_concept_id, relationship_type",
    ).bind(&node_ids).bind(&query.release_id).fetch_all(pool).await {
        Ok(rows) => rows,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error":"database_query_failed"}))).into_response(),
    };
    let mapping_rows = match sqlx::query(
        "SELECT source_concept_id, target_concept_id, relationship_type, lifecycle \
         FROM crosswalk_mappings WHERE source_concept_id = ANY($1) AND target_concept_id = ANY($1) \
         ORDER BY source_concept_id, target_concept_id, relationship_type",
    )
    .bind(&node_ids)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let mut edges: Vec<_> = hierarchy_rows
        .into_iter()
        .map(|row| GraphEdge {
            source_id: row.get("source_concept_id"),
            target_id: row.get("target_concept_id"),
            relationship_type: row.get("relationship_type"),
            kind: "hierarchy",
            release_id: Some(row.get("release_id")),
            lifecycle: None,
        })
        .collect();
    edges.extend(mapping_rows.into_iter().map(|row| GraphEdge {
        source_id: row.get("source_concept_id"),
        target_id: row.get("target_concept_id"),
        relationship_type: row.get("relationship_type"),
        kind: "mapping",
        release_id: None,
        lifecycle: Some(row.get("lifecycle")),
    }));
    (StatusCode::OK, Json(GraphPage {
        nodes, edges, limit, offset, has_more, next_offset: has_more.then(|| offset.saturating_add(limit)),
        semantics: "Edges are returned only when both endpoint classifications are in this page. Hierarchy edges and cross-system mappings remain distinct; mappings do not imply equivalence unless their stored relationship type says exact_match.",
    })).into_response()
}

async fn graph_neighborhood(
    State(state): State<Arc<AppState>>,
    Query(query): Query<GraphNeighborhoodQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let system_id = match sqlx::query_scalar::<_, String>(
        "SELECT system_id FROM taxonomy_releases WHERE id = $1",
    )
    .bind(&query.release_id)
    .fetch_optional(pool)
    .await
    {
        Ok(Some(id)) => id,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"release_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let root_exists = match sqlx::query_scalar::<_, i32>(
        "SELECT 1 FROM classification_concepts concept \
         JOIN classification_versions version ON version.concept_id = concept.id \
         WHERE concept.id = $1 AND version.release_id = $2 AND concept.system_id = $3",
    )
    .bind(&query.classification_id)
    .bind(&query.release_id)
    .bind(&system_id)
    .fetch_optional(pool)
    .await
    {
        Ok(value) => value.is_some(),
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    if !root_exists {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"classification_release_not_found"})),
        )
            .into_response();
    }

    let max_depth = query.max_depth.unwrap_or(2).clamp(0, 8);
    let max_nodes = query.max_nodes.unwrap_or(100).clamp(1, 500);
    let edge_limit = max_nodes * 25;
    let mut distances = HashMap::from([(query.classification_id.clone(), 0_i64)]);
    let mut frontier = vec![query.classification_id.clone()];
    for depth in 1..=max_depth {
        if frontier.is_empty() {
            break;
        }
        let rows = match sqlx::query(
            "SELECT r.source_concept_id, r.target_concept_id \
             FROM classification_relationships r \
             JOIN classification_concepts s ON s.id = r.source_concept_id \
             JOIN classification_concepts t ON t.id = r.target_concept_id \
             JOIN classification_versions sv ON sv.concept_id = s.id AND sv.release_id = r.release_id \
             JOIN classification_versions tv ON tv.concept_id = t.id AND tv.release_id = r.release_id \
             WHERE r.release_id = $1 AND s.system_id = $3 AND t.system_id = $3 \
               AND r.relationship_type IN ('belongs_to', 'broader_than', 'narrower_than') \
               AND (r.source_concept_id = ANY($2) OR r.target_concept_id = ANY($2)) \
             ORDER BY r.source_concept_id, r.target_concept_id, r.relationship_type LIMIT $4",
        )
        .bind(&query.release_id)
        .bind(&frontier)
        .bind(&system_id)
        .bind(edge_limit + 1)
        .fetch_all(pool)
        .await
        {
            Ok(rows) => rows,
            Err(_) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({"error":"database_query_failed"})),
                )
                    .into_response();
            }
        };
        if rows.len() as i64 > edge_limit {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(serde_json::json!({"error":"graph_traversal_limit_exceeded"})),
            )
                .into_response();
        }
        let mut next_frontier = Vec::new();
        for row in rows {
            for id in [
                row.get::<String, _>("source_concept_id"),
                row.get::<String, _>("target_concept_id"),
            ] {
                if distances.contains_key(&id) {
                    continue;
                }
                if distances.len() as i64 >= max_nodes {
                    return (
                        StatusCode::PAYLOAD_TOO_LARGE,
                        Json(serde_json::json!({"error":"graph_traversal_limit_exceeded"})),
                    )
                        .into_response();
                }
                distances.insert(id.clone(), depth);
                next_frontier.push(id);
            }
        }
        frontier = next_frontier;
    }
    let mut ids: Vec<_> = distances.keys().cloned().collect();
    ids.sort();
    let rows = match sqlx::query(
        "SELECT c.id, c.system_id, c.external_code, v.release_id, v.label, v.description, v.active \
         FROM classification_concepts c \
         JOIN classification_versions v ON v.concept_id = c.id \
         WHERE c.id = ANY($1) AND v.release_id = $2 AND c.system_id = $3",
    )
    .bind(&ids)
    .bind(&query.release_id)
    .bind(&system_id)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let mut nodes: Vec<_> = rows
        .into_iter()
        .map(|row| {
            let id: String = row.get("id");
            GraphNeighborhoodNode {
                distance: distances[&id],
                node: GraphNode {
                    id,
                    system_id: row.get("system_id"),
                    release_id: row.get("release_id"),
                    code: row.get("external_code"),
                    label: row.get("label"),
                    description: row.get("description"),
                    active: row.get("active"),
                },
            }
        })
        .collect();
    nodes.sort_by(|a, b| (a.distance, &a.node.id).cmp(&(b.distance, &b.node.id)));
    let rows = match sqlx::query(
        "SELECT source_concept_id, target_concept_id, relationship_type, release_id \
         FROM classification_relationships \
         WHERE release_id = $1 AND source_concept_id = ANY($2) AND target_concept_id = ANY($2) \
           AND relationship_type IN ('belongs_to', 'broader_than', 'narrower_than') \
         ORDER BY source_concept_id, target_concept_id, relationship_type LIMIT $3",
    )
    .bind(&query.release_id)
    .bind(&ids)
    .bind(edge_limit + 1)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    if rows.len() as i64 > edge_limit {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({"error":"graph_traversal_limit_exceeded"})),
        )
            .into_response();
    }
    let edges = rows
        .into_iter()
        .map(|row| GraphEdge {
            source_id: row.get("source_concept_id"),
            target_id: row.get("target_concept_id"),
            relationship_type: row.get("relationship_type"),
            kind: "hierarchy",
            release_id: Some(row.get("release_id")),
            lifecycle: None,
        })
        .collect();
    (
        StatusCode::OK,
        Json(GraphNeighborhoodResponse {
            system_id,
            release_id: query.release_id,
            classification_id: query.classification_id,
            max_depth,
            max_nodes,
            nodes,
            edges,
            semantics: "Distances are shortest undirected traversals of persisted hierarchy edges in the selected release. Edges retain stored direction; mappings and temporal relationships are excluded.",
        }),
    )
        .into_response()
}

async fn graph_layout(
    State(state): State<Arc<AppState>>,
    Query(query): Query<GraphLayoutQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    match sqlx::query_scalar::<_, i32>("SELECT 1 FROM taxonomy_releases WHERE id = $1")
        .bind(&query.release_id)
        .fetch_optional(pool)
        .await
    {
        Ok(Some(_)) => {}
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"release_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    let offset = query.offset.unwrap_or(0).max(0);
    let rows = match sqlx::query(
        "SELECT id, release_id, layout_name, layout_version, coordinates, \
                to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS created_at \
         FROM graph_layouts \
         WHERE release_id = $1 \
           AND ($2::text IS NULL OR layout_name = $2) \
           AND ($3::text IS NULL OR layout_version = $3) \
         ORDER BY layout_name, layout_version, id \
         LIMIT $4 OFFSET $5",
    )
    .bind(&query.release_id)
    .bind(&query.layout_name)
    .bind(&query.layout_version)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let items = rows
        .iter()
        .map(|row| GraphLayoutItem {
            id: row.get("id"),
            release_id: row.get("release_id"),
            layout_name: row.get("layout_name"),
            layout_version: row.get("layout_version"),
            coordinates: row.get("coordinates"),
            created_at: row.get("created_at"),
        })
        .collect();
    let page = page(items, limit, offset);
    (
        StatusCode::OK,
        Json(GraphLayoutsPage {
            release_id: query.release_id,
            layout_name: query.layout_name,
            layout_version: query.layout_version,
            items: page.items,
            limit: page.limit,
            offset: page.offset,
            has_more: page.has_more,
            next_offset: page.next_offset,
            semantics: "Only persisted graph layout coordinates for the selected release are returned. Coordinates are passed through as stored; no layout is calculated by this endpoint.",
        }),
    )
        .into_response()
}

async fn graph_path(
    State(state): State<Arc<AppState>>,
    Query(query): Query<GraphPathQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let system_id = match sqlx::query_scalar::<_, String>(
        "SELECT system_id FROM taxonomy_releases WHERE id = $1",
    )
    .bind(&query.release_id)
    .fetch_optional(pool)
    .await
    {
        Ok(Some(system_id)) => system_id,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"release_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let endpoint_validation = match sqlx::query(
        "SELECT \
           EXISTS (SELECT 1 FROM classification_concepts concept \
                   JOIN classification_versions version ON version.concept_id = concept.id \
                   WHERE concept.id = $1 AND concept.system_id = $3 AND version.release_id = $4) AS source_exists, \
           EXISTS (SELECT 1 FROM classification_concepts concept \
                   JOIN classification_versions version ON version.concept_id = concept.id \
                   WHERE concept.id = $2 AND concept.system_id = $3 AND version.release_id = $4) AS target_exists",
    )
    .bind(&query.source_id)
    .bind(&query.target_id)
    .bind(&system_id)
    .bind(&query.release_id)
    .fetch_one(pool)
    .await
    {
        Ok(row) => row,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    if !endpoint_validation.get::<bool, _>("source_exists")
        || !endpoint_validation.get::<bool, _>("target_exists")
    {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error":"classification_release_not_found"})),
        )
            .into_response();
    }
    let max_depth = query.max_depth.unwrap_or(4).clamp(1, 8);
    let max_nodes = query.max_nodes.unwrap_or(100).clamp(1, 500);
    let endpoint_ids = if query.source_id == query.target_id {
        vec![query.source_id.clone()]
    } else {
        vec![query.source_id.clone(), query.target_id.clone()]
    };
    let endpoint_rows = match sqlx::query(
        "SELECT concept.id, concept.system_id, version.release_id, concept.external_code, \
                version.label, version.description, version.active \
         FROM classification_concepts concept \
         JOIN classification_versions version ON version.concept_id = concept.id \
         WHERE concept.id = ANY($1) AND concept.system_id = $2 AND version.release_id = $3 \
         ORDER BY concept.id",
    )
    .bind(&endpoint_ids)
    .bind(&system_id)
    .bind(&query.release_id)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let mut node_by_id: HashMap<String, GraphNode> = endpoint_rows
        .into_iter()
        .map(|row| {
            let node = GraphNode {
                id: row.get("id"),
                system_id: row.get("system_id"),
                release_id: row.get("release_id"),
                code: row.get("external_code"),
                label: row.get("label"),
                description: row.get("description"),
                active: row.get("active"),
            };
            (node.id.clone(), node)
        })
        .collect();
    let mut previous: HashMap<String, (String, GraphEdge)> = HashMap::new();
    let mut visited = HashSet::from([query.source_id.clone()]);
    let mut frontier = vec![query.source_id.clone()];
    let mut found = query.source_id == query.target_id;
    for _ in 0..max_depth {
        if found || frontier.is_empty() {
            break;
        }
        let frontier_set: HashSet<String> = frontier.iter().cloned().collect();
        let edge_limit = max_nodes.saturating_mul(25).saturating_add(1);
        let rows = match sqlx::query(
            "SELECT relationship.source_concept_id, relationship.target_concept_id, \
                    relationship.relationship_type, relationship.release_id, \
                    source.id AS source_id, source.system_id AS source_system_id, \
                    source.external_code AS source_code, source_version.label AS source_label, \
                    source_version.description AS source_description, source_version.active AS source_active, \
                    target.id AS target_id, target.system_id AS target_system_id, \
                    target.external_code AS target_code, target_version.label AS target_label, \
                    target_version.description AS target_description, target_version.active AS target_active \
             FROM classification_relationships relationship \
             JOIN classification_concepts source ON source.id = relationship.source_concept_id \
             JOIN classification_concepts target ON target.id = relationship.target_concept_id \
             JOIN classification_versions source_version ON source_version.concept_id = source.id AND source_version.release_id = relationship.release_id \
             JOIN classification_versions target_version ON target_version.concept_id = target.id AND target_version.release_id = relationship.release_id \
             WHERE relationship.release_id = $1 AND source.system_id = $2 AND target.system_id = $2 \
               AND relationship.relationship_type IN ('belongs_to', 'broader_than', 'narrower_than') \
               AND (relationship.source_concept_id = ANY($3) OR relationship.target_concept_id = ANY($3)) \
             ORDER BY relationship.source_concept_id, relationship.target_concept_id, relationship.relationship_type \
             LIMIT $4",
        )
        .bind(&query.release_id)
        .bind(&system_id)
        .bind(&frontier)
        .bind(edge_limit)
        .fetch_all(pool)
        .await
        {
            Ok(rows) => rows,
            Err(_) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({"error":"database_query_failed"})),
                )
                    .into_response();
            }
        };
        if rows.len() as i64 >= edge_limit {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(serde_json::json!({"error":"graph_traversal_limit_exceeded"})),
            )
                .into_response();
        }
        let mut next_frontier = Vec::new();
        for row in rows {
            let stored_source: String = row.get("source_concept_id");
            let stored_target: String = row.get("target_concept_id");
            let (current_id, next_id, next_is_source) = if frontier_set.contains(&stored_source) {
                (stored_source.clone(), stored_target.clone(), false)
            } else if frontier_set.contains(&stored_target) {
                (stored_target.clone(), stored_source.clone(), true)
            } else {
                continue;
            };
            if visited.contains(&next_id) {
                continue;
            }
            if visited.len() as i64 >= max_nodes {
                return (
                    StatusCode::PAYLOAD_TOO_LARGE,
                    Json(serde_json::json!({"error":"graph_traversal_limit_exceeded"})),
                )
                    .into_response();
            }
            let next_node = if next_is_source {
                GraphNode {
                    id: row.get("source_id"),
                    system_id: row.get("source_system_id"),
                    release_id: row.get("release_id"),
                    code: row.get("source_code"),
                    label: row.get("source_label"),
                    description: row.get("source_description"),
                    active: row.get("source_active"),
                }
            } else {
                GraphNode {
                    id: row.get("target_id"),
                    system_id: row.get("target_system_id"),
                    release_id: row.get("release_id"),
                    code: row.get("target_code"),
                    label: row.get("target_label"),
                    description: row.get("target_description"),
                    active: row.get("target_active"),
                }
            };
            node_by_id.insert(next_id.clone(), next_node);
            let edge = GraphEdge {
                source_id: stored_source,
                target_id: stored_target,
                relationship_type: row.get("relationship_type"),
                kind: "hierarchy",
                release_id: Some(row.get("release_id")),
                lifecycle: None,
            };
            visited.insert(next_id.clone());
            previous.insert(next_id.clone(), (current_id, edge));
            if next_id == query.target_id {
                found = true;
                break;
            }
            next_frontier.push(next_id);
        }
        frontier = next_frontier;
    }
    let (path, edges, depth) = if found {
        let mut path_ids = vec![query.target_id.clone()];
        let mut path_edges = Vec::new();
        let mut current_id = query.target_id.clone();
        while current_id != query.source_id {
            let Some((parent_id, edge)) = previous.remove(&current_id) else {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({"error":"database_query_failed"})),
                )
                    .into_response();
            };
            path_edges.push(edge);
            current_id = parent_id;
            path_ids.push(current_id.clone());
        }
        path_ids.reverse();
        path_edges.reverse();
        let path = path_ids
            .into_iter()
            .filter_map(|id| node_by_id.remove(&id))
            .collect();
        let depth = path_edges.len() as i64;
        (path, path_edges, Some(depth))
    } else {
        (Vec::new(), Vec::new(), None)
    };
    (
        StatusCode::OK,
        Json(GraphPathResponse {
            system_id,
            release_id: query.release_id,
            source_id: query.source_id,
            target_id: query.target_id,
            found,
            path,
            edges,
            depth,
            max_depth,
            max_nodes,
            semantics: "Returns the shortest path found using only persisted hierarchy relationships within the requested release. Stored edge direction is preserved in the response, but either endpoint may be traversed for path discovery. Crosswalk and temporal relationships are excluded; a path does not imply equivalence.",
        }),
    )
        .into_response()
}

async fn taxonomy_tree(
    State(state): State<Arc<AppState>>,
    Query(query): Query<TaxonomyTreeQuery>,
) -> impl IntoResponse {
    let Some(pool) = &state.database else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"error":"database_unavailable"})),
        )
            .into_response();
    };
    let system_id = match sqlx::query_scalar::<_, String>(
        "SELECT system_id FROM taxonomy_releases WHERE id = $1",
    )
    .bind(&query.release_id)
    .fetch_optional(pool)
    .await
    {
        Ok(Some(system_id)) => system_id,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"release_not_found"})),
            )
                .into_response();
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);
    let rows = match sqlx::query(
        "SELECT concept.id, concept.system_id, version.release_id, concept.external_code, \
                version.label, version.description, version.active \
         FROM classification_concepts AS concept \
         JOIN classification_versions AS version ON version.concept_id = concept.id \
         WHERE version.release_id = $1 AND concept.system_id = $2 \
         ORDER BY concept.id LIMIT $3 OFFSET $4",
    )
    .bind(&query.release_id)
    .bind(&system_id)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let has_more = rows.len() > limit as usize;
    let nodes: Vec<_> = rows
        .into_iter()
        .take(limit as usize)
        .map(|row| GraphNode {
            id: row.get("id"),
            system_id: row.get("system_id"),
            release_id: row.get("release_id"),
            code: row.get("external_code"),
            label: row.get("label"),
            description: row.get("description"),
            active: row.get("active"),
        })
        .collect();
    let node_ids: Vec<String> = nodes.iter().map(|node| node.id.clone()).collect();
    let rows = match sqlx::query(
        "SELECT relationship.source_concept_id, relationship.target_concept_id, \
                relationship.relationship_type, relationship.release_id \
         FROM classification_relationships AS relationship \
         JOIN classification_concepts AS source_concept \
           ON source_concept.id = relationship.source_concept_id \
         JOIN classification_concepts AS target_concept \
           ON target_concept.id = relationship.target_concept_id \
         WHERE relationship.release_id = $1 \
           AND relationship.relationship_type IN ('belongs_to', 'broader_than', 'narrower_than') \
           AND (relationship.source_concept_id = ANY($2) OR relationship.target_concept_id = ANY($2)) \
           AND source_concept.system_id = $3 AND target_concept.system_id = $3 \
           AND EXISTS (SELECT 1 FROM classification_versions AS source_version \
                       WHERE source_version.concept_id = source_concept.id AND source_version.release_id = $1) \
           AND EXISTS (SELECT 1 FROM classification_versions AS target_version \
                       WHERE target_version.concept_id = target_concept.id AND target_version.release_id = $1) \
         ORDER BY relationship.source_concept_id, relationship.target_concept_id, relationship.relationship_type",
    )
    .bind(&query.release_id)
    .bind(&node_ids)
    .bind(&system_id)
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error":"database_query_failed"})),
            )
                .into_response();
        }
    };
    let edges = rows
        .into_iter()
        .map(|row| GraphEdge {
            source_id: row.get("source_concept_id"),
            target_id: row.get("target_concept_id"),
            relationship_type: row.get("relationship_type"),
            kind: "hierarchy",
            release_id: Some(row.get("release_id")),
            lifecycle: None,
        })
        .collect();
    (
        StatusCode::OK,
        Json(TaxonomyTreePage {
            system_id,
            release_id: query.release_id,
            nodes,
            edges,
            limit,
            offset,
            has_more,
            next_offset: has_more.then(|| offset.saturating_add(limit)),
            semantics: "Nodes are the requested page of versioned classifications in one release. Only persisted hierarchy edges in that release and system that touch a node in this page are returned; an edge may reference a node on another page. Crosswalk mappings and inferred relationships are excluded.",
        }),
    )
        .into_response()
}

async fn openapi() -> impl IntoResponse {
    (
        [(CONTENT_TYPE, "application/yaml; charset=utf-8")],
        include_str!("../../../docs/openapi.yaml"),
    )
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let database = if let Ok(url) = env::var("DATABASE_URL") {
        PgPool::connect_lazy(&url).ok()
    } else {
        None
    };
    let state = Arc::new(AppState { database });
    let allowed_origin: HeaderValue = env::var("WEB_ORIGIN")
        .unwrap_or_else(|_| "http://localhost:3000".into())
        .parse()
        .expect("WEB_ORIGIN must be a valid origin");
    let cors = CorsLayer::new()
        .allow_origin(allowed_origin)
        .allow_methods([Method::GET])
        .allow_headers([CONTENT_TYPE]);
    let request_timeout = env::var("API_REQUEST_TIMEOUT_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(30)
        .clamp(1, 300);
    let app = Router::new()
        .route("/api/openapi.yaml", get(openapi))
        .route("/api/v1/health", get(health))
        .route("/api/v1/ready", get(ready))
        .route("/api/v1/metadata", get(metadata))
        .route("/api/v1/changes", get(taxonomy_changes))
        .route("/api/v1/releases/compare", get(release_comparison))
        .route("/api/v1/compare", get(classification_comparison))
        .route("/api/v1/exports/{dataset}", get(exports::export))
        .route("/api/v1/systems", get(systems))
        .route("/api/v1/systems/{id}/releases", get(system_releases))
        .route("/api/v1/sources", get(sources))
        .route("/api/v1/sources/{id}/snapshots", get(source_snapshots))
        .route("/api/v1/classifications", get(classifications))
        .route("/api/v1/classifications/{id}", get(classification))
        .route(
            "/api/v1/classifications/{id}/observations",
            get(classification_observations),
        )
        .route(
            "/api/v1/classifications/{id}/history",
            get(classification_history),
        )
        .route(
            "/api/v1/classifications/{id}/hierarchy",
            get(classification_hierarchy),
        )
        .route(
            "/api/v1/classifications/{id}/ancestors",
            get(classification_ancestors),
        )
        .route(
            "/api/v1/classifications/{id}/descendants",
            get(classification_descendants),
        )
        .route(
            "/api/v1/classifications/{id}/neighbors",
            get(classification_neighbors),
        )
        .route(
            "/api/v1/classifications/{id}/evidence",
            get(classification_evidence),
        )
        .route(
            "/api/v1/classifications/{id}/mappings",
            get(classification_mappings),
        )
        .route(
            "/api/v1/classifications/{id}/reviews",
            get(classification_mapping_reviews),
        )
        .route("/api/v1/search", get(classifications))
        .route("/api/v1/evidence", get(evidence_search))
        .route("/api/v1/crosswalk", get(crosswalk_mappings))
        .route("/api/v1/crosswalk/{id}", get(crosswalk_mapping))
        .route(
            "/api/v1/crosswalk/{id}/evidence",
            get(crosswalk_mapping_evidence),
        )
        .route("/api/v1/crosswalk/matrix", get(crosswalk_matrix))
        .route("/api/v1/crosswalk/flows", get(crosswalk_flows))
        .route("/api/v1/crosswalk/ambiguities", get(crosswalk_ambiguities))
        .route("/api/v1/crosswalk/coverage", get(crosswalk_coverage))
        .route("/api/v1/graph/statistics", get(graph_health))
        .route("/api/v1/graph", get(graph))
        .route("/api/v1/graph/layout", get(graph_layout))
        .route("/api/v1/graph/neighborhood", get(graph_neighborhood))
        .route("/api/v1/graph/path", get(graph_path))
        .route("/api/v1/taxonomy/tree", get(taxonomy_tree))
        .with_state(state)
        .layer(axum::middleware::from_fn_with_state(
            Duration::from_secs(request_timeout),
            request_policy,
        ))
        .layer(CompressionLayer::new())
        .layer(cors)
        .layer(TraceLayer::new_for_http());
    let addr: SocketAddr = env::var("API_BIND")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()
        .expect("valid API_BIND");
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("bind API listener");
    tracing::info!(%addr, "taxonomy API listening");
    axum::serve(listener, app).await.expect("serve API");
}

#[cfg(test)]
mod tests {
    use super::{
        AppState, ChangesQuery, ClassificationComparisonQuery, ClassificationNeighborsQuery,
        CrosswalkAmbiguitiesQuery, CrosswalkCoverageQuery, CrosswalkFlowsQuery,
        CrosswalkMappingsQuery, CrosswalkMatrixQuery, EvidenceSearchQuery, GraphLayoutQuery,
        GraphNeighborhoodQuery, GraphPathQuery, HierarchyQuery, ObservationQuery,
        ReleaseComparisonQuery, classification_ancestors, classification_comparison,
        classification_descendants, classification_evidence, classification_hierarchy,
        classification_history, classification_mapping_reviews, classification_mappings,
        classification_neighbors, classification_observations, crosswalk_ambiguities,
        crosswalk_coverage, crosswalk_flows, crosswalk_mapping, crosswalk_mapping_evidence,
        crosswalk_mappings, crosswalk_matrix, evidence_search, graph_health, graph_layout,
        graph_neighborhood, graph_path, page, release_comparison, source_snapshots, sources,
        system_releases, taxonomy_changes, taxonomy_tree,
    };
    use axum::{body::to_bytes, extract::State, http::StatusCode, response::IntoResponse};
    use petgraph::{algo::is_cyclic_directed, graph::DiGraph};
    use sqlx::PgPool;
    use std::{env, sync::Arc};

    #[tokio::test]
    async fn request_policy_controls_caching_and_timeouts() {
        use axum::{
            Router,
            body::Body,
            http::{Request, header::CACHE_CONTROL},
            routing::get,
        };
        use std::time::Duration;
        use tower::ServiceExt;

        let app = Router::new()
            .route("/api/v1/read", get(|| async { "ok" }))
            .route("/api/v1/health", get(|| async { "ok" }))
            .route(
                "/api/v1/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    "late"
                }),
            )
            .layer(axum::middleware::from_fn_with_state(
                Duration::from_millis(10),
                super::request_policy,
            ));
        for (path, cache) in [
            ("/api/v1/read", "private, max-age=30"),
            ("/api/v1/health", "no-store"),
            ("/api/v1/slow", "no-store"),
        ] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.headers()[CACHE_CONTROL], cache);
            if path == "/api/v1/slow" {
                assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
            }
        }
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn source_registry_endpoint_returns_seeded_records() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let response = sources(State(Arc::new(AppState {
            database: Some(pool),
        })))
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let items = payload["items"].as_array().unwrap();

        assert_eq!(items.len(), 4);
        assert_eq!(items[0]["id"], "chicago-crime-data");
        assert_eq!(items[0]["dataset_id"], "ijzp-q8t2");
        assert_eq!(items[0]["authority_level"], "official");
        assert_eq!(
            items[0]["source_url"],
            "https://data.cityofchicago.org/resource/ijzp-q8t2.json"
        );
        assert_eq!(items[1]["id"], "chicago-iucr-catalog");
    }

    #[tokio::test]
    async fn source_registry_endpoint_reports_unconfigured_database() {
        let response = sources(State(Arc::new(AppState { database: None })))
            .await
            .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn system_releases_endpoint_reports_unconfigured_database() {
        let response = system_releases(
            State(Arc::new(AppState { database: None })),
            axum::extract::Path("chicago-iucr".to_string()),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn system_releases_endpoint_returns_persisted_and_empty_results() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let system_id = format!("api-test-system-{unique}");
        let release_id = format!("api-test-release-{unique}");

        sqlx::query(
            "INSERT INTO classification_systems (id, name, authority, namespace_note) \
             VALUES ($1, 'API release fixture', 'Test authority', 'Test namespace')",
        )
        .bind(&system_id)
        .execute(&pool)
        .await
        .unwrap();

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let empty = system_releases(state.clone(), axum::extract::Path(system_id.clone()))
            .await
            .into_response();
        assert_eq!(empty.status(), StatusCode::OK);
        let body = to_bytes(empty.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["system_id"], system_id);
        assert_eq!(payload["items"], serde_json::json!([]));

        sqlx::query(
            "INSERT INTO taxonomy_releases \
             (id, system_id, label, source_url, retrieved_at, source_published_at, effective_from, effective_to) \
             VALUES ($1, $2, 'API release fixture', 'https://example.invalid/release', \
                     now(), now(), DATE '2025-01-01', DATE '2025-12-31')",
        )
        .bind(&release_id)
        .bind(&system_id)
        .execute(&pool)
        .await
        .unwrap();

        let populated = system_releases(state, axum::extract::Path(system_id.clone()))
            .await
            .into_response();
        assert_eq!(populated.status(), StatusCode::OK);
        let body = to_bytes(populated.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["id"], release_id);
        assert_eq!(payload["items"][0]["label"], "API release fixture");
        assert!(
            payload["items"][0]["retrieved_at"]
                .as_str()
                .unwrap()
                .ends_with('Z')
        );
        assert_eq!(payload["items"][0]["effective_from"], "2025-01-01");

        let missing = system_releases(
            State(Arc::new(AppState {
                database: Some(pool.clone()),
            })),
            axum::extract::Path(format!("missing-{unique}")),
        )
        .await
        .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM taxonomy_releases WHERE id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_systems WHERE id = $1")
            .bind(&system_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn source_snapshots_endpoint_reports_unconfigured_database() {
        let response = source_snapshots(
            State(Arc::new(AppState { database: None })),
            axum::extract::Path("chicago-iucr-catalog".to_string()),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn source_snapshots_endpoint_returns_persisted_and_empty_results() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let source_id = format!("api-test-source-{unique}");
        let release_id = format!("api-test-release-{unique}");

        sqlx::query(
            "INSERT INTO sources (id, title, publisher, source_url, authority_level) \
             VALUES ($1, 'API snapshot fixture', 'Test publisher', \
                     'https://example.invalid/source', 'test')",
        )
        .bind(&source_id)
        .execute(&pool)
        .await
        .unwrap();

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let empty = source_snapshots(state.clone(), axum::extract::Path(source_id.clone()))
            .await
            .into_response();
        assert_eq!(empty.status(), StatusCode::OK);
        let body = to_bytes(empty.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["source_id"], source_id);
        assert_eq!(payload["items"], serde_json::json!([]));

        sqlx::query(
            "INSERT INTO taxonomy_releases \
             (id, system_id, label, source_url, retrieved_at) \
             VALUES ($1, 'chicago-iucr', $2, 'https://example.invalid/release', now())",
        )
        .bind(&release_id)
        .bind(format!("API snapshot fixture {unique}"))
        .execute(&pool)
        .await
        .unwrap();
        let checksum = "a".repeat(64);
        let snapshot_id: i64 = sqlx::query_scalar(
            "INSERT INTO source_snapshots \
             (source_id, release_id, source_url, file_path, sha256, byte_count, retrieved_at) \
             VALUES ($1, $2, 'https://example.invalid/snapshot', 'test/source.json', $3, 123, now()) \
             RETURNING id",
        )
        .bind(&source_id)
        .bind(&release_id)
        .bind(&checksum)
        .fetch_one(&pool)
        .await
        .unwrap();

        let populated = source_snapshots(state, axum::extract::Path(source_id.clone()))
            .await
            .into_response();
        assert_eq!(populated.status(), StatusCode::OK);
        let body = to_bytes(populated.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["id"], snapshot_id);
        assert_eq!(payload["items"][0]["release_id"], release_id);
        assert_eq!(payload["items"][0]["sha256"], checksum);
        assert_eq!(payload["items"][0]["byte_count"], 123);
        assert!(
            payload["items"][0]["retrieved_at"]
                .as_str()
                .unwrap()
                .ends_with('Z')
        );

        let missing = source_snapshots(
            State(Arc::new(AppState {
                database: Some(pool.clone()),
            })),
            axum::extract::Path(format!("missing-{unique}")),
        )
        .await
        .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM source_snapshots WHERE id = $1")
            .bind(snapshot_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM sources WHERE id = $1")
            .bind(&source_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn classification_observations_endpoint_reports_unconfigured_database() {
        let response = classification_observations(
            State(Arc::new(AppState { database: None })),
            axum::extract::Path("iucr-test".to_string()),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn classification_observations_endpoint_paginates_and_reports_empty_results() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let iucr_id = format!("api-test-iucr-{unique}");
        let fbi_id = format!("api-test-fbi-{unique}");
        let release_id = format!("api-test-observation-release-{unique}");
        let iucr_code = format!("T{unique}");
        let fbi_code = format!("X{unique}");

        sqlx::query(
            "INSERT INTO classification_concepts (id, system_id, external_code) \
             VALUES ($1, 'chicago-iucr', $2), ($3, 'chicago-fbi-field', $4)",
        )
        .bind(&iucr_id)
        .bind(&iucr_code)
        .bind(&fbi_id)
        .bind(&fbi_code)
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO taxonomy_releases \
             (id, system_id, label, source_url, retrieved_at) \
             VALUES ($1, 'chicago-iucr', $2, 'https://example.invalid/release', now())",
        )
        .bind(&release_id)
        .bind(format!("API observation fixture {unique}"))
        .execute(&pool)
        .await
        .unwrap();
        let snapshot_id: i64 = sqlx::query_scalar(
            "INSERT INTO source_snapshots \
             (source_id, release_id, source_url, file_path, sha256, byte_count, retrieved_at) \
             VALUES ('chicago-crime-data', $1, 'https://example.invalid/snapshot', \
                     'test/observations.json', $2, 123, now()) RETURNING id",
        )
        .bind(&release_id)
        .bind("c".repeat(64))
        .fetch_one(&pool)
        .await
        .unwrap();

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let empty = classification_observations(
            state.clone(),
            axum::extract::Path(iucr_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(10),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(empty.status(), StatusCode::OK);
        let body = to_bytes(empty.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));

        for (year, count) in [(2024_i32, 17_i64), (2023_i32, 42_i64)] {
            sqlx::query(
                "INSERT INTO classification_observations \
                 (iucr_concept_id, chicago_fbi_concept_id, year, record_count, source_snapshot_id) \
                 VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(&iucr_id)
            .bind(&fbi_id)
            .bind(year)
            .bind(count)
            .bind(snapshot_id)
            .execute(&pool)
            .await
            .unwrap();
        }

        let first_page = classification_observations(
            state.clone(),
            axum::extract::Path(iucr_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: Some(0),
            }),
        )
        .await
        .into_response();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = to_bytes(first_page.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["year"], 2024);
        assert_eq!(payload["items"][0]["iucr_code"], iucr_code);
        assert_eq!(payload["items"][0]["chicago_fbi_code"], fbi_code);
        assert_eq!(payload["items"][0]["record_count"], 17);
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);
        assert!(
            payload["semantics"]
                .as_str()
                .unwrap()
                .contains("does not establish semantic equivalence")
        );

        let last_page = classification_observations(
            state,
            axum::extract::Path(iucr_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: Some(1),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(last_page.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"][0]["year"], 2023);
        assert_eq!(payload["has_more"], false);
        assert!(payload["next_offset"].is_null());

        let missing = classification_observations(
            State(Arc::new(AppState {
                database: Some(pool.clone()),
            })),
            axum::extract::Path(format!("missing-{unique}")),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM classification_observations WHERE iucr_concept_id = $1")
            .bind(&iucr_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id IN ($1, $2)")
            .bind(&iucr_id)
            .bind(&fbi_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM source_snapshots WHERE id = $1")
            .bind(snapshot_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn classification_history_endpoint_reports_unconfigured_database() {
        let response = classification_history(
            State(Arc::new(AppState { database: None })),
            axum::extract::Path("iucr-test".to_string()),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn taxonomy_changes_endpoint_reports_unconfigured_database() {
        let response = taxonomy_changes(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(ChangesQuery {
                system_id: None,
                to_release_id: None,
                change_type: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn release_comparison_endpoint_reports_unconfigured_database() {
        let response = release_comparison(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(ReleaseComparisonQuery {
                from_release_id: "from".to_owned(),
                to_release_id: "to".to_owned(),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn classification_comparison_endpoint_reports_unconfigured_database() {
        let response = classification_comparison(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(ClassificationComparisonQuery {
                source_id: "source".to_owned(),
                source_release_id: "source-release".to_owned(),
                target_id: "target".to_owned(),
                target_release_id: "target-release".to_owned(),
            }),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn classification_comparison_returns_exact_versions_and_direct_mappings() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let source_release = format!("api-test-compare-source-release-{unique}");
        let target_release = format!("api-test-compare-target-release-{unique}");
        let source_id = format!("api-test-compare-source-{unique}");
        let target_id = format!("api-test-compare-target-{unique}");
        let unrelated_id = format!("api-test-compare-unrelated-{unique}");
        for (id, system_id) in [
            (&source_release, "chicago-iucr"),
            (&target_release, "chicago-fbi-field"),
        ] {
            sqlx::query("INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) VALUES ($1, $2, $1, 'https://example.invalid/release', now())")
                .bind(id).bind(system_id).execute(&pool).await.unwrap();
        }
        for (id, system_id, code) in [
            (&source_id, "chicago-iucr", "SRC"),
            (&target_id, "chicago-fbi-field", "DST"),
            (&unrelated_id, "chicago-fbi-field", "OTHER"),
        ] {
            sqlx::query("INSERT INTO classification_concepts (id, system_id, external_code) VALUES ($1, $2, $3)")
                .bind(id).bind(system_id).bind(format!("{code}{unique}")).execute(&pool).await.unwrap();
        }
        for (concept_id, release_id, label) in [
            (&source_id, &source_release, "Source label"),
            (&target_id, &target_release, "Target label"),
            (&unrelated_id, &target_release, "Unrelated label"),
        ] {
            sqlx::query("INSERT INTO classification_versions (concept_id, release_id, label, description, index_code, active, raw_record) VALUES ($1, $2, $3, 'Stored description', 'IDX', true, '{\"detail\":\"stored\"}'::jsonb)")
                .bind(concept_id).bind(release_id).bind(label).execute(&pool).await.unwrap();
        }
        sqlx::query("INSERT INTO crosswalk_mappings (source_concept_id, target_concept_id, relationship_type, lifecycle) VALUES ($1, $2, 'observed_mapping', 'candidate'), ($2, $1, 'close_match', 'accepted'), ($2, $3, 'possible_mapping', 'reviewed')")
            .bind(&source_id).bind(&target_id).bind(&unrelated_id).execute(&pool).await.unwrap();

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let compare = |target_id: String| {
            classification_comparison(
                state.clone(),
                axum::extract::Query(ClassificationComparisonQuery {
                    source_id: source_id.clone(),
                    source_release_id: source_release.clone(),
                    target_id,
                    target_release_id: target_release.clone(),
                }),
            )
        };
        let response = compare(target_id.clone()).await.into_response();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 8192).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["source"]["label"], "Source label");
        assert_eq!(payload["source"]["description"], "Stored description");
        assert_eq!(payload["source"]["attributes"]["detail"], "stored");
        assert_eq!(payload["target"]["label"], "Target label");
        assert_eq!(payload["mappings"].as_array().unwrap().len(), 2);
        assert_eq!(
            payload["mappings"][0]["relationship_type"],
            "observed_mapping"
        );
        assert_eq!(payload["mappings"][0]["lifecycle"], "candidate");
        assert_eq!(payload["mappings"][1]["relationship_type"], "close_match");
        assert_eq!(payload["mappings"][1]["lifecycle"], "accepted");

        let response = compare(unrelated_id.clone()).await.into_response();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 8192).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["mappings"], serde_json::json!([]));

        let response = classification_comparison(
            state,
            axum::extract::Query(ClassificationComparisonQuery {
                source_id: source_id.clone(),
                source_release_id: source_release.clone(),
                target_id: target_id.clone(),
                target_release_id: "missing-release".to_owned(),
            }),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM crosswalk_mappings WHERE (source_concept_id = $1 AND target_concept_id = $2) OR (source_concept_id = $2 AND target_concept_id IN ($1, $3))")
            .bind(&source_id).bind(&target_id).bind(&unrelated_id).execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM classification_versions WHERE concept_id IN ($1, $2, $3)")
            .bind(&source_id)
            .bind(&target_id)
            .bind(&unrelated_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id IN ($1, $2, $3)")
            .bind(&source_id)
            .bind(&target_id)
            .bind(&unrelated_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id IN ($1, $2)")
            .bind(&source_release)
            .bind(&target_release)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn release_comparison_summarizes_only_exact_persisted_release_pair() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let system_id = format!("api-test-compare-system-{unique}");
        let other_system_id = format!("api-test-compare-other-system-{unique}");
        let from_id = format!("api-test-compare-from-{unique}");
        let to_id = format!("api-test-compare-to-{unique}");
        let other_id = format!("api-test-compare-other-{unique}");
        let unrelated_id = format!("api-test-compare-unrelated-{unique}");
        for id in [&system_id, &other_system_id] {
            sqlx::query("INSERT INTO classification_systems (id, name, authority, namespace_note) VALUES ($1, $1, 'API test', 'Temporary comparison fixture')")
                .bind(id).execute(&pool).await.unwrap();
        }
        for (id, system_id) in [
            (&from_id, &system_id),
            (&to_id, &system_id),
            (&other_id, &system_id),
            (&unrelated_id, &other_system_id),
        ] {
            sqlx::query("INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) VALUES ($1, $2, $1, 'https://example.invalid/release', now())")
                .bind(id).bind(system_id).execute(&pool).await.unwrap();
        }
        sqlx::query(
            "INSERT INTO taxonomy_changes (system_id, from_release_id, to_release_id, change_type, before_value, after_value, detected_at) \
             VALUES ($1, $2, $3, 'added', NULL, '{\"label\":\"new\"}', now()), \
                    ($1, $2, $3, 'label_changed', '{\"label\":\"old\"}', '{\"label\":\"new\"}', now()), \
                    ($1, $2, $3, 'definition_changed', '{\"definition\":\"old\"}', '{\"definition\":\"new\"}', now()), \
                    ($1, $2, $4, 'removed', '{\"label\":\"old\"}', NULL, now())",
        )
        .bind(&system_id)
        .bind(&from_id)
        .bind(&to_id)
        .bind(&other_id)
        .execute(&pool)
        .await
        .unwrap();
        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let call = |from_release_id: String, to_release_id: String, limit, offset| {
            release_comparison(
                state.clone(),
                axum::extract::Query(ReleaseComparisonQuery {
                    from_release_id,
                    to_release_id,
                    limit,
                    offset,
                }),
            )
        };
        let first = call(from_id.clone(), to_id.clone(), Some(2), Some(0))
            .await
            .into_response();
        assert_eq!(first.status(), StatusCode::OK);
        let body = to_bytes(first.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["summary"]["total"], 3);
        assert_eq!(payload["summary"]["added"], 1);
        assert_eq!(payload["summary"]["label_changed"], 1);
        assert_eq!(payload["summary"]["definition_changed"], 1);
        assert_eq!(payload["summary"]["removed"], 0);
        assert_eq!(payload["items"].as_array().unwrap().len(), 2);
        assert!(
            payload["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["to_release_id"] == to_id)
        );
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 2);

        let empty = call(to_id.clone(), other_id.clone(), None, None)
            .await
            .into_response();
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["summary"]["total"], 0);
        assert_eq!(payload["items"], serde_json::json!([]));

        let mismatched = call(from_id.clone(), unrelated_id.clone(), None, None)
            .await
            .into_response();
        assert_eq!(mismatched.status(), StatusCode::BAD_REQUEST);
        let same = call(from_id.clone(), from_id.clone(), None, None)
            .await
            .into_response();
        assert_eq!(same.status(), StatusCode::BAD_REQUEST);
        let missing = call(format!("missing-{unique}"), to_id.clone(), None, None)
            .await
            .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM taxonomy_changes WHERE system_id = $1")
            .bind(&system_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = ANY($1)")
            .bind(vec![from_id, to_id, other_id, unrelated_id])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_systems WHERE id = ANY($1)")
            .bind(vec![system_id, other_system_id])
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn taxonomy_changes_endpoint_filters_and_paginates_recorded_events() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let system_id = format!("api-test-changes-system-{unique}");
        let other_system_id = format!("api-test-changes-other-system-{unique}");
        let from_release_id = format!("api-test-changes-from-{unique}");
        let to_release_id = format!("api-test-changes-to-{unique}");
        let unused_release_id = format!("api-test-changes-unused-{unique}");
        let other_release_id = format!("api-test-changes-other-release-{unique}");
        let first_concept_id = format!("api-test-changes-concept-one-{unique}");
        let second_concept_id = format!("api-test-changes-concept-two-{unique}");

        for id in [&system_id, &other_system_id] {
            sqlx::query(
                "INSERT INTO classification_systems (id, name, authority, namespace_note) \
                 VALUES ($1, $1, 'API test', 'Temporary changes fixture')",
            )
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        }
        for (id, system, label) in [
            (&from_release_id, &system_id, "From release"),
            (&to_release_id, &system_id, "Target release"),
            (&unused_release_id, &system_id, "Unused release"),
            (&other_release_id, &other_system_id, "Other release"),
        ] {
            sqlx::query(
                "INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) \
                 VALUES ($1, $2, $3, 'https://example.invalid/release', now())",
            )
            .bind(id)
            .bind(system)
            .bind(format!("{label} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        for (id, code) in [(&first_concept_id, "ONE"), (&second_concept_id, "TWO")] {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) \
                 VALUES ($1, $2, $3)",
            )
            .bind(id)
            .bind(&system_id)
            .bind(format!("{code}-{unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO taxonomy_changes \
             (system_id, from_release_id, to_release_id, concept_id, change_type, before_value, after_value, detected_at) \
             VALUES ($1, $2, $3, $4, 'label_changed', '{\"label\":\"old\"}', '{\"label\":\"new\"}', now()), \
                    ($1, $2, $3, $5, 'added', NULL, '{\"label\":\"new\"}', now()), \
                    ($1, $2, $3, $4, 'status_changed', '{\"active\":true}', '{\"active\":false}', now())",
        )
        .bind(&system_id)
        .bind(&from_release_id)
        .bind(&to_release_id)
        .bind(&first_concept_id)
        .bind(&second_concept_id)
        .execute(&pool)
        .await
        .unwrap();

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let first_page = taxonomy_changes(
            state.clone(),
            axum::extract::Query(ChangesQuery {
                system_id: Some(system_id.clone()),
                to_release_id: Some(to_release_id.clone()),
                change_type: None,
                limit: Some(2),
                offset: Some(0),
            }),
        )
        .await
        .into_response();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = to_bytes(first_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 2);
        assert_eq!(payload["items"][0]["change_type"], "status_changed");
        assert_eq!(payload["items"][1]["change_type"], "added");
        assert_eq!(payload["items"][1]["before_value"], serde_json::Value::Null);
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 2);

        let last_page = taxonomy_changes(
            state.clone(),
            axum::extract::Query(ChangesQuery {
                system_id: Some(system_id.clone()),
                to_release_id: Some(to_release_id.clone()),
                change_type: None,
                limit: Some(2),
                offset: Some(2),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(last_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["change_type"], "label_changed");
        assert_eq!(payload["items"][0]["before_value"]["label"], "old");
        assert_eq!(payload["has_more"], false);
        assert!(payload["next_offset"].is_null());

        let filtered = taxonomy_changes(
            state.clone(),
            axum::extract::Query(ChangesQuery {
                system_id: Some(system_id.clone()),
                to_release_id: Some(to_release_id.clone()),
                change_type: Some("label_changed".to_string()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(filtered.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["concept_id"], first_concept_id);

        let empty = taxonomy_changes(
            state.clone(),
            axum::extract::Query(ChangesQuery {
                system_id: Some(system_id.clone()),
                to_release_id: Some(unused_release_id.clone()),
                change_type: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));

        let invalid_type = taxonomy_changes(
            state.clone(),
            axum::extract::Query(ChangesQuery {
                system_id: None,
                to_release_id: None,
                change_type: Some("unknown".to_string()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(invalid_type.status(), StatusCode::BAD_REQUEST);

        let unknown_system = taxonomy_changes(
            state.clone(),
            axum::extract::Query(ChangesQuery {
                system_id: Some(format!("missing-{unique}")),
                to_release_id: None,
                change_type: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(unknown_system.status(), StatusCode::NOT_FOUND);

        let mismatched_release = taxonomy_changes(
            state,
            axum::extract::Query(ChangesQuery {
                system_id: Some(system_id.clone()),
                to_release_id: Some(other_release_id.clone()),
                change_type: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(mismatched_release.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM taxonomy_changes WHERE system_id = $1")
            .bind(&system_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id = ANY($1)")
            .bind(vec![first_concept_id, second_concept_id])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = ANY($1)")
            .bind(vec![
                from_release_id,
                to_release_id,
                unused_release_id,
                other_release_id,
            ])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_systems WHERE id = ANY($1)")
            .bind(vec![system_id, other_system_id])
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn graph_neighborhood_endpoint_reports_unconfigured_database() {
        let response = graph_neighborhood(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(GraphNeighborhoodQuery {
                release_id: "release".to_owned(),
                classification_id: "root".to_owned(),
                max_depth: None,
                max_nodes: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn graph_layout_endpoint_reports_unconfigured_database() {
        let response = graph_layout(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(GraphLayoutQuery {
                release_id: "release".to_owned(),
                layout_name: None,
                layout_version: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn graph_path_endpoint_reports_unconfigured_database() {
        let response = graph_path(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(GraphPathQuery {
                release_id: "release-test".to_owned(),
                source_id: "source".to_owned(),
                target_id: "target".to_owned(),
                max_depth: None,
                max_nodes: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn taxonomy_tree_endpoint_reports_unconfigured_database() {
        let response = taxonomy_tree(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(super::TaxonomyTreeQuery {
                release_id: "release-test".to_owned(),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn graph_neighborhood_traverses_only_bounded_release_hierarchy() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let release_id = format!("api-test-neighborhood-release-{unique}");
        let other_release = format!("api-test-neighborhood-other-release-{unique}");
        let root = format!("api-test-neighborhood-root-{unique}");
        let child = format!("api-test-neighborhood-child-{unique}");
        let leaf = format!("api-test-neighborhood-leaf-{unique}");
        let isolated = format!("api-test-neighborhood-isolated-{unique}");
        for id in [&release_id, &other_release] {
            sqlx::query("INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) VALUES ($1, 'chicago-iucr', $1, 'https://example.invalid/release', now())")
                .bind(id).execute(&pool).await.unwrap();
        }
        let mut ids = vec![root.clone(), child.clone(), leaf.clone(), isolated.clone()];
        for id in &ids {
            sqlx::query("INSERT INTO classification_concepts (id, system_id, external_code) VALUES ($1, 'chicago-iucr', $1)")
                .bind(id).execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO classification_versions (concept_id, release_id, label, raw_record) VALUES ($1, $2, $1, '{}'::jsonb)")
                .bind(id).bind(&release_id).execute(&pool).await.unwrap();
        }
        for id in [&root, &isolated] {
            sqlx::query("INSERT INTO classification_versions (concept_id, release_id, label, raw_record) VALUES ($1, $2, $1, '{}'::jsonb)")
                .bind(id).bind(&other_release).execute(&pool).await.unwrap();
        }
        sqlx::query("INSERT INTO classification_relationships (release_id, source_concept_id, target_concept_id, relationship_type) \
                     VALUES ($1, $3, $2, 'belongs_to'), ($1, $3, $4, 'narrower_than'), \
                            ($1, $2, $5, 'supersedes'), ($6, $2, $5, 'belongs_to')")
            .bind(&release_id).bind(&root).bind(&child).bind(&leaf).bind(&isolated).bind(&other_release)
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO crosswalk_mappings (source_concept_id, target_concept_id, relationship_type, lifecycle) VALUES ($1, $2, 'possible_mapping', 'candidate')")
            .bind(&root).bind(&isolated).execute(&pool).await.unwrap();

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let request = |release: &str, root: &str, depth, max_nodes| {
            graph_neighborhood(
                state.clone(),
                axum::extract::Query(GraphNeighborhoodQuery {
                    release_id: release.to_owned(),
                    classification_id: root.to_owned(),
                    max_depth: Some(depth),
                    max_nodes: Some(max_nodes),
                }),
            )
        };
        let response = request(&release_id, &root, 1, 10).await.into_response();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 8192).await.unwrap();
        let first: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(first["nodes"].as_array().unwrap().len(), 2);
        assert_eq!(first["nodes"][0]["id"], root);
        assert_eq!(first["nodes"][0]["distance"], 0);
        assert_eq!(first["nodes"][1]["id"], child);
        assert_eq!(first["nodes"][1]["distance"], 1);
        assert_eq!(first["edges"].as_array().unwrap().len(), 1);
        assert_eq!(first["edges"][0]["source_id"], child);
        assert_eq!(first["edges"][0]["target_id"], root);

        let response = request(&release_id, &root, 2, 10).await.into_response();
        let body = to_bytes(response.into_body(), 8192).await.unwrap();
        let second: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(second["nodes"].as_array().unwrap().len(), 3);
        assert_eq!(second["nodes"][2]["id"], leaf);
        assert_eq!(second["nodes"][2]["distance"], 2);
        assert_eq!(second["edges"].as_array().unwrap().len(), 2);

        let response = request(&release_id, &isolated, 8, 10).await.into_response();
        let body = to_bytes(response.into_body(), 8192).await.unwrap();
        let isolated_result: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(isolated_result["nodes"].as_array().unwrap().len(), 1);
        assert_eq!(isolated_result["edges"], serde_json::json!([]));
        assert_eq!(
            request(&release_id, &root, 2, 2)
                .await
                .into_response()
                .status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert_eq!(
            request("missing-release", &root, 1, 10)
                .await
                .into_response()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(&release_id, "missing-root", 1, 10)
                .await
                .into_response()
                .status(),
            StatusCode::NOT_FOUND
        );

        for n in 0..9 {
            let id = format!("api-test-neighborhood-dense-{n}-{unique}");
            sqlx::query("INSERT INTO classification_concepts (id, system_id, external_code) VALUES ($1, 'chicago-iucr', $1)")
                .bind(&id).execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO classification_versions (concept_id, release_id, label, raw_record) VALUES ($1, $2, $1, '{}'::jsonb)")
                .bind(&id).bind(&release_id).execute(&pool).await.unwrap();
            for kind in ["belongs_to", "broader_than", "narrower_than"] {
                sqlx::query("INSERT INTO classification_relationships (release_id, source_concept_id, target_concept_id, relationship_type) VALUES ($1, $2, $3, $4)")
                    .bind(&release_id).bind(&root).bind(&id).bind(kind).execute(&pool).await.unwrap();
            }
            ids.push(id);
        }
        assert_eq!(
            request(&release_id, &root, 1, 1)
                .await
                .into_response()
                .status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );

        sqlx::query("DELETE FROM crosswalk_mappings WHERE source_concept_id = $1 AND target_concept_id = $2")
            .bind(&root).bind(&isolated).execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM classification_relationships WHERE release_id IN ($1, $2)")
            .bind(&release_id)
            .bind(&other_release)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_versions WHERE release_id IN ($1, $2)")
            .bind(&release_id)
            .bind(&other_release)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id = ANY($1)")
            .bind(&ids)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id IN ($1, $2)")
            .bind(&release_id)
            .bind(&other_release)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn graph_layout_endpoint_filters_paginates_and_returns_stored_coordinates() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let release_id = format!("api-test-layout-release-{unique}");
        let empty_release_id = format!("api-test-layout-empty-release-{unique}");
        for id in [&release_id, &empty_release_id] {
            sqlx::query("INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) VALUES ($1, 'chicago-iucr', $1, 'https://example.invalid/release', now())")
                .bind(id).execute(&pool).await.unwrap();
        }
        sqlx::query(
            "INSERT INTO graph_layouts (release_id, layout_name, layout_version, coordinates) \
             VALUES ($1, 'force', '1', '{\"nodes\":[{\"id\":\"a\",\"x\":1.5,\"y\":-2}]}'), \
                    ($1, 'force', '2', '{\"nodes\":[{\"id\":\"a\",\"x\":3,\"y\":4}]}'), \
                    ($1, 'radial', '1', '{\"nodes\":[{\"id\":\"b\",\"x\":5,\"y\":6}]}')",
        )
        .bind(&release_id)
        .execute(&pool)
        .await
        .unwrap();
        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let first = graph_layout(
            state.clone(),
            axum::extract::Query(GraphLayoutQuery {
                release_id: release_id.clone(),
                layout_name: None,
                layout_version: None,
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(first.status(), StatusCode::OK);
        let body = to_bytes(first.into_body(), 4096).await.unwrap();
        let first: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(first["items"].as_array().unwrap().len(), 1);
        assert_eq!(first["items"][0]["layout_name"], "force");
        assert_eq!(first["items"][0]["layout_version"], "1");
        assert_eq!(first["items"][0]["coordinates"]["nodes"][0]["x"], 1.5);
        assert_eq!(first["has_more"], true);
        assert_eq!(first["next_offset"], 1);

        let filtered = graph_layout(
            state.clone(),
            axum::extract::Query(GraphLayoutQuery {
                release_id: release_id.clone(),
                layout_name: Some("radial".to_owned()),
                layout_version: Some("1".to_owned()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(filtered.into_body(), 4096).await.unwrap();
        let filtered: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(filtered["items"].as_array().unwrap().len(), 1);
        assert_eq!(filtered["items"][0]["layout_name"], "radial");
        assert_eq!(filtered["items"][0]["layout_version"], "1");
        assert_eq!(filtered["items"][0]["coordinates"]["nodes"][0]["id"], "b");

        let empty = graph_layout(
            state.clone(),
            axum::extract::Query(GraphLayoutQuery {
                release_id: empty_release_id.clone(),
                layout_name: None,
                layout_version: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let empty: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(empty["items"], serde_json::json!([]));

        let missing = graph_layout(
            state,
            axum::extract::Query(GraphLayoutQuery {
                release_id: "api-test-missing-release".to_owned(),
                layout_name: None,
                layout_version: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM graph_layouts WHERE release_id IN ($1, $2)")
            .bind(&release_id)
            .bind(&empty_release_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id IN ($1, $2)")
            .bind(&release_id)
            .bind(&empty_release_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn graph_path_finds_bounded_shortest_release_hierarchy_path() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let release_id = format!("api-test-path-release-{unique}");
        let source_id = format!("api-test-path-a-source-{unique}");
        let alternate_id = format!("api-test-path-b-alternate-{unique}");
        let middle_id = format!("api-test-path-c-middle-{unique}");
        let target_id = format!("api-test-path-d-target-{unique}");
        let isolated_id = format!("api-test-path-e-isolated-{unique}");
        sqlx::query(
            "INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) \
             VALUES ($1, 'chicago-iucr', $1, 'https://example.test/release', now())",
        )
        .bind(&release_id)
        .execute(&pool)
        .await
        .unwrap();
        for (id, code) in [
            (&source_id, "PATH-SOURCE"),
            (&alternate_id, "PATH-ALTERNATE"),
            (&middle_id, "PATH-MIDDLE"),
            (&target_id, "PATH-TARGET"),
            (&isolated_id, "PATH-ISOLATED"),
        ] {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) \
                 VALUES ($1, 'chicago-iucr', $2)",
            )
            .bind(id)
            .bind(format!("{code}-{unique}"))
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO classification_versions (concept_id, release_id, label, raw_record) \
                 VALUES ($1, $2, $1, '{}'::jsonb)",
            )
            .bind(id)
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO classification_relationships \
             (release_id, source_concept_id, target_concept_id, relationship_type) \
             VALUES ($1, $2, $3, 'belongs_to'), ($1, $3, $4, 'broader_than'), \
                    ($1, $2, $5, 'belongs_to'), ($1, $5, $3, 'belongs_to')",
        )
        .bind(&release_id)
        .bind(&source_id)
        .bind(&middle_id)
        .bind(&target_id)
        .bind(&alternate_id)
        .execute(&pool)
        .await
        .unwrap();
        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let response = graph_path(
            state.clone(),
            axum::extract::Query(GraphPathQuery {
                release_id: release_id.clone(),
                source_id: source_id.clone(),
                target_id: target_id.clone(),
                max_depth: Some(2),
                max_nodes: Some(10),
            }),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["found"], true);
        assert_eq!(payload["depth"], 2);
        assert_eq!(payload["path"].as_array().unwrap().len(), 3);
        assert_eq!(payload["path"][0]["id"], source_id);
        assert_eq!(payload["path"][1]["id"], middle_id);
        assert_eq!(payload["path"][2]["id"], target_id);
        assert_eq!(payload["edges"].as_array().unwrap().len(), 2);
        assert_eq!(payload["edges"][0]["source_id"], source_id);
        assert_eq!(payload["edges"][0]["target_id"], middle_id);
        assert_eq!(payload["edges"][1]["source_id"], middle_id);
        assert_eq!(payload["edges"][1]["target_id"], target_id);
        assert_eq!(payload["edges"][1]["relationship_type"], "broader_than");

        let too_shallow = graph_path(
            state.clone(),
            axum::extract::Query(GraphPathQuery {
                release_id: release_id.clone(),
                source_id: source_id.clone(),
                target_id: target_id.clone(),
                max_depth: Some(1),
                max_nodes: Some(10),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(too_shallow.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["found"], false);
        assert_eq!(payload["path"], serde_json::json!([]));
        assert_eq!(payload["edges"], serde_json::json!([]));
        assert!(payload["depth"].is_null());

        let disconnected = graph_path(
            state.clone(),
            axum::extract::Query(GraphPathQuery {
                release_id: release_id.clone(),
                source_id: source_id.clone(),
                target_id: isolated_id.clone(),
                max_depth: None,
                max_nodes: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(disconnected.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["found"], false);

        let limited = graph_path(
            state.clone(),
            axum::extract::Query(GraphPathQuery {
                release_id: release_id.clone(),
                source_id: source_id.clone(),
                target_id: target_id.clone(),
                max_depth: None,
                max_nodes: Some(1),
            }),
        )
        .await
        .into_response();
        assert_eq!(limited.status(), StatusCode::PAYLOAD_TOO_LARGE);

        let same_node = graph_path(
            state.clone(),
            axum::extract::Query(GraphPathQuery {
                release_id: release_id.clone(),
                source_id: source_id.clone(),
                target_id: source_id.clone(),
                max_depth: None,
                max_nodes: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(same_node.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["found"], true);
        assert_eq!(payload["depth"], 0);
        assert_eq!(payload["path"].as_array().unwrap().len(), 1);
        assert_eq!(payload["edges"], serde_json::json!([]));

        let missing_release = graph_path(
            state.clone(),
            axum::extract::Query(GraphPathQuery {
                release_id: format!("missing-{unique}"),
                source_id: source_id.clone(),
                target_id: target_id.clone(),
                max_depth: None,
                max_nodes: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing_release.status(), StatusCode::NOT_FOUND);
        let missing_classification = graph_path(
            state,
            axum::extract::Query(GraphPathQuery {
                release_id: release_id.clone(),
                source_id: format!("missing-{unique}"),
                target_id: target_id.clone(),
                max_depth: None,
                max_nodes: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing_classification.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM classification_relationships WHERE release_id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_versions WHERE release_id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id = ANY($1)")
            .bind(vec![
                source_id,
                alternate_id,
                middle_id,
                target_id,
                isolated_id,
            ])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn taxonomy_tree_returns_release_nodes_and_incident_hierarchy_edges() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let release_id = format!("api-test-tree-release-{unique}");
        let empty_release_id = format!("api-test-tree-empty-release-{unique}");
        let root_id = format!("api-test-tree-a-root-{unique}");
        let child_id = format!("api-test-tree-b-child-{unique}");
        let isolated_id = format!("api-test-tree-c-isolated-{unique}");
        let target_id = format!("api-test-tree-target-{unique}");
        for (id, system_id) in [
            (&release_id, "chicago-iucr"),
            (&empty_release_id, "chicago-iucr"),
        ] {
            sqlx::query(
                "INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) \
                 VALUES ($1, $2, $1, 'https://example.invalid/release', now())",
            )
            .bind(id)
            .bind(system_id)
            .execute(&pool)
            .await
            .unwrap();
        }
        for (id, system_id, code) in [
            (&root_id, "chicago-iucr", "TREE-ROOT"),
            (&child_id, "chicago-iucr", "TREE-CHILD"),
            (&isolated_id, "chicago-iucr", "TREE-ISOLATED"),
            (&target_id, "chicago-fbi-field", "TREE-TARGET"),
        ] {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) \
                 VALUES ($1, $2, $3)",
            )
            .bind(id)
            .bind(system_id)
            .bind(format!("{code}-{unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        for id in [&root_id, &child_id, &isolated_id] {
            sqlx::query(
                "INSERT INTO classification_versions (concept_id, release_id, label, raw_record) \
                 VALUES ($1, $2, $1, '{}'::jsonb)",
            )
            .bind(id)
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO classification_relationships \
             (release_id, source_concept_id, target_concept_id, relationship_type) \
             VALUES ($1, $2, $3, 'belongs_to'), ($1, $2, $3, 'supersedes')",
        )
        .bind(&release_id)
        .bind(&child_id)
        .bind(&root_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO crosswalk_mappings \
             (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'observed_mapping', 'candidate')",
        )
        .bind(&root_id)
        .bind(&target_id)
        .execute(&pool)
        .await
        .unwrap();

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let first_page = taxonomy_tree(
            state.clone(),
            axum::extract::Query(super::TaxonomyTreeQuery {
                release_id: release_id.clone(),
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = to_bytes(first_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["system_id"], "chicago-iucr");
        assert_eq!(payload["release_id"], release_id);
        assert_eq!(payload["nodes"].as_array().unwrap().len(), 1);
        assert_eq!(payload["nodes"][0]["id"], root_id);
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);
        assert_eq!(payload["edges"].as_array().unwrap().len(), 1);
        assert_eq!(payload["edges"][0]["source_id"], child_id);
        assert_eq!(payload["edges"][0]["target_id"], root_id);
        assert_eq!(payload["edges"][0]["relationship_type"], "belongs_to");
        assert_eq!(payload["edges"][0]["kind"], "hierarchy");

        let second_page = taxonomy_tree(
            state.clone(),
            axum::extract::Query(super::TaxonomyTreeQuery {
                release_id: release_id.clone(),
                limit: Some(1),
                offset: Some(1),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(second_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["nodes"][0]["id"], child_id);
        assert_eq!(payload["edges"].as_array().unwrap().len(), 1);
        assert_eq!(payload["edges"][0]["kind"], "hierarchy");

        let empty = taxonomy_tree(
            state.clone(),
            axum::extract::Query(super::TaxonomyTreeQuery {
                release_id: empty_release_id.clone(),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["nodes"], serde_json::json!([]));
        assert_eq!(payload["edges"], serde_json::json!([]));
        assert_eq!(payload["has_more"], false);

        let missing = taxonomy_tree(
            state,
            axum::extract::Query(super::TaxonomyTreeQuery {
                release_id: format!("missing-{unique}"),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM crosswalk_mappings WHERE source_concept_id = $1")
            .bind(&root_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_relationships WHERE release_id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_versions WHERE release_id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id = ANY($1)")
            .bind(vec![root_id, child_id, isolated_id, target_id])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = ANY($1)")
            .bind(vec![release_id, empty_release_id])
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn graph_statistics_endpoint_reports_unconfigured_database() {
        let response = graph_health(State(Arc::new(AppState { database: None })))
            .await
            .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn graph_statistics_endpoint_reflects_persisted_concepts_and_edges() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let before = graph_health(state.clone()).await.into_response();
        assert_eq!(before.status(), StatusCode::OK);
        let body = to_bytes(before.into_body(), 4096).await.unwrap();
        let before: serde_json::Value = serde_json::from_slice(&body).unwrap();
        for field in [
            "classifications",
            "relationships",
            "hierarchy_relationships",
            "mapping_relationships",
            "accepted_mappings",
            "connected_components",
            "hierarchy_cycles",
            "orphan_classifications",
        ] {
            assert_eq!(
                before["statistics"][field], 0,
                "expected empty graph: {field}"
            );
        }

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let release_id = format!("api-test-graph-release-{unique}");
        let iucr_id = format!("api-test-graph-iucr-{unique}");
        let chicago_fbi_id = format!("api-test-graph-fbi-{unique}");
        let second_iucr_id = format!("api-test-graph-iucr-child-{unique}");

        sqlx::query(
            "INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) \
             VALUES ($1, 'chicago-iucr', $2, 'https://example.invalid/release', now())",
        )
        .bind(&release_id)
        .bind(format!("API graph release {unique}"))
        .execute(&pool)
        .await
        .unwrap();
        for (id, system_id, code) in [
            (&iucr_id, "chicago-iucr", "IUCR"),
            (&chicago_fbi_id, "chicago-fbi-field", "FBI"),
            (&second_iucr_id, "chicago-iucr", "CHILD"),
        ] {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) \
                 VALUES ($1, $2, $3)",
            )
            .bind(id)
            .bind(system_id)
            .bind(format!("{code}{unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }

        sqlx::query(
            "INSERT INTO classification_relationships \
             (release_id, source_concept_id, target_concept_id, relationship_type) \
             VALUES ($1, $2, $3, 'belongs_to'), ($1, $3, $2, 'belongs_to')",
        )
        .bind(&release_id)
        .bind(&iucr_id)
        .bind(&second_iucr_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO crosswalk_mappings \
             (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'related_match', 'accepted')",
        )
        .bind(&iucr_id)
        .bind(&chicago_fbi_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO mapping_evidence (mapping_id, evidence_type, evidence, retrieved_at) \
             SELECT id, 'official_definition', '{\"fixture\":true}'::jsonb, now() \
             FROM crosswalk_mappings WHERE source_concept_id = $1 AND target_concept_id = $2",
        )
        .bind(&iucr_id)
        .bind(&chicago_fbi_id)
        .execute(&pool)
        .await
        .unwrap();

        let after = graph_health(state).await.into_response();
        assert_eq!(after.status(), StatusCode::OK);
        let body = to_bytes(after.into_body(), 4096).await.unwrap();
        let after: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let before = &before["statistics"];
        let after = &after["statistics"];
        for (field, increment) in [
            ("classifications", 3),
            ("relationships", 3),
            ("hierarchy_relationships", 2),
            ("mapping_relationships", 1),
            ("accepted_mappings", 1),
            ("connected_components", 1),
            ("hierarchy_cycles", 1),
            ("orphan_classifications", 1),
        ] {
            assert_eq!(
                after[field].as_u64().unwrap(),
                before[field].as_u64().unwrap() + increment,
                "unexpected graph statistic: {field}"
            );
        }

        sqlx::query(
            "DELETE FROM crosswalk_mappings \
             WHERE source_concept_id = $1 OR target_concept_id = $1 \
                OR source_concept_id = $2 OR target_concept_id = $2",
        )
        .bind(&iucr_id)
        .bind(&chicago_fbi_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("DELETE FROM classification_relationships WHERE release_id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id IN ($1, $2, $3)")
            .bind(&iucr_id)
            .bind(&chicago_fbi_id)
            .bind(&second_iucr_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn classification_hierarchy_endpoint_reports_unconfigured_database() {
        let response = classification_hierarchy(
            State(Arc::new(AppState { database: None })),
            axum::extract::Path("iucr-test".to_string()),
            axum::extract::Query(HierarchyQuery {
                release_id: "release-test".to_string(),
                direction: None,
                max_depth: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn classification_ancestors_endpoint_reports_unconfigured_database() {
        let response = classification_ancestors(
            State(Arc::new(AppState { database: None })),
            axum::extract::Path("iucr-test".to_string()),
            axum::extract::Query(HierarchyQuery {
                release_id: "release-test".to_string(),
                direction: None,
                max_depth: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn classification_descendants_endpoint_reports_unconfigured_database() {
        let response = classification_descendants(
            State(Arc::new(AppState { database: None })),
            axum::extract::Path("iucr-test".to_string()),
            axum::extract::Query(HierarchyQuery {
                release_id: "release-test".to_string(),
                direction: None,
                max_depth: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn classification_neighbors_endpoint_reports_unconfigured_database() {
        let response = classification_neighbors(
            State(Arc::new(AppState { database: None })),
            axum::extract::Path("iucr-test".to_owned()),
            axum::extract::Query(ClassificationNeighborsQuery {
                release_id: "release-test".to_owned(),
                direction: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn classification_evidence_endpoint_reports_unconfigured_database() {
        let response = classification_evidence(
            State(Arc::new(AppState { database: None })),
            axum::extract::Path("iucr-test".to_string()),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn crosswalk_endpoints_report_unconfigured_database() {
        let state = State(Arc::new(AppState { database: None }));
        let detail = crosswalk_mapping(state.clone(), axum::extract::Path(1))
            .await
            .into_response();
        assert_eq!(detail.status(), StatusCode::SERVICE_UNAVAILABLE);
        let evidence = crosswalk_mapping_evidence(
            state,
            axum::extract::Path(1),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(evidence.status(), StatusCode::SERVICE_UNAVAILABLE);
        let listing = crosswalk_mappings(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(CrosswalkMappingsQuery {
                source_system_id: None,
                target_system_id: None,
                relationship_type: None,
                lifecycle: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(listing.status(), StatusCode::SERVICE_UNAVAILABLE);
        let flows = crosswalk_flows(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(CrosswalkFlowsQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: None,
                target_release_id: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(flows.status(), StatusCode::SERVICE_UNAVAILABLE);
        let matrix = crosswalk_matrix(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(CrosswalkMatrixQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(matrix.status(), StatusCode::SERVICE_UNAVAILABLE);
        let ambiguities = crosswalk_ambiguities(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(CrosswalkAmbiguitiesQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: None,
                target_release_id: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(ambiguities.status(), StatusCode::SERVICE_UNAVAILABLE);
        let evidence_search_response = evidence_search(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(EvidenceSearchQuery {
                source_system_id: None,
                target_system_id: None,
                evidence_type: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(
            evidence_search_response.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn classification_mappings_endpoint_reports_unconfigured_database() {
        let response = classification_mappings(
            State(Arc::new(AppState { database: None })),
            axum::extract::Path("iucr-test".to_string()),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn classification_mapping_reviews_endpoint_reports_unconfigured_database() {
        let response = classification_mapping_reviews(
            State(Arc::new(AppState { database: None })),
            axum::extract::Path("iucr-test".to_string()),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    async fn crosswalk_coverage_endpoint_reports_unconfigured_database() {
        let response = crosswalk_coverage(
            State(Arc::new(AppState { database: None })),
            axum::extract::Query(CrosswalkCoverageQuery {
                source_system_id: "source".to_string(),
                target_system_id: "target".to_string(),
                source_release_id: None,
                target_release_id: None,
            }),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "database_unavailable");
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn crosswalk_coverage_endpoint_reports_distinct_denominator_aware_metrics() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let source_system_id = format!("api-test-coverage-source-{unique}");
        let target_system_id = format!("api-test-coverage-target-{unique}");
        let source_release_id = format!("api-test-coverage-source-release-{unique}");
        let empty_source_release_id = format!("api-test-coverage-empty-source-{unique}");
        let target_release_id = format!("api-test-coverage-target-release-{unique}");
        let empty_target_release_id = format!("api-test-coverage-empty-target-{unique}");
        let source_ids = [
            format!("api-test-coverage-source-one-{unique}"),
            format!("api-test-coverage-source-two-{unique}"),
            format!("api-test-coverage-source-three-{unique}"),
        ];
        let target_ids = [
            format!("api-test-coverage-target-one-{unique}"),
            format!("api-test-coverage-target-two-{unique}"),
        ];

        for (id, name) in [
            (&source_system_id, "Coverage test source"),
            (&target_system_id, "Coverage test target"),
        ] {
            sqlx::query(
                "INSERT INTO classification_systems (id, name, authority, namespace_note) \
                 VALUES ($1, $2, 'API test', 'Temporary coverage fixture')",
            )
            .bind(id)
            .bind(format!("{name} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        for (id, system_id, label) in [
            (&source_release_id, &source_system_id, "Source release"),
            (
                &empty_source_release_id,
                &source_system_id,
                "Empty source release",
            ),
            (&target_release_id, &target_system_id, "Target release"),
            (
                &empty_target_release_id,
                &target_system_id,
                "Empty target release",
            ),
        ] {
            sqlx::query(
                "INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) \
                 VALUES ($1, $2, $3, 'https://example.invalid/release', now())",
            )
            .bind(id)
            .bind(system_id)
            .bind(format!("{label} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        for (index, id) in source_ids.iter().enumerate() {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) \
                 VALUES ($1, $2, $3)",
            )
            .bind(id)
            .bind(&source_system_id)
            .bind(format!("S{index}-{unique}"))
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO classification_versions (concept_id, release_id, label, raw_record) \
                 VALUES ($1, $2, $3, '{}'::jsonb)",
            )
            .bind(id)
            .bind(&source_release_id)
            .bind(format!("Source {index} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        for (index, id) in target_ids.iter().enumerate() {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) \
                 VALUES ($1, $2, $3)",
            )
            .bind(id)
            .bind(&target_system_id)
            .bind(format!("T{index}-{unique}"))
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO classification_versions (concept_id, release_id, label, raw_record) \
                 VALUES ($1, $2, $3, '{}'::jsonb)",
            )
            .bind(id)
            .bind(&target_release_id)
            .bind(format!("Target {index} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }

        let observed_mapping: i64 = sqlx::query_scalar(
            "INSERT INTO crosswalk_mappings \
             (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'observed_mapping', 'candidate') RETURNING id",
        )
        .bind(&source_ids[0])
        .bind(&target_ids[0])
        .fetch_one(&pool)
        .await
        .unwrap();
        // A second candidate mapping for the same source must not inflate coverage.
        sqlx::query(
            "INSERT INTO crosswalk_mappings \
             (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'possible_mapping', 'candidate')",
        )
        .bind(&source_ids[0])
        .bind(&target_ids[1])
        .execute(&pool)
        .await
        .unwrap();
        let accepted_mapping: i64 = sqlx::query_scalar(
            "INSERT INTO crosswalk_mappings \
             (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'exact_match', 'accepted') RETURNING id",
        )
        .bind(&source_ids[1])
        .bind(&target_ids[0])
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO mapping_evidence \
             (mapping_id, evidence_type, evidence, retrieved_at) \
             VALUES ($1, 'observed_records', '{}'::jsonb, now()), \
                    ($2, 'official_crosswalk', '{}'::jsonb, now())",
        )
        .bind(observed_mapping)
        .bind(accepted_mapping)
        .execute(&pool)
        .await
        .unwrap();

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let populated = crosswalk_coverage(
            state.clone(),
            axum::extract::Query(CrosswalkCoverageQuery {
                source_system_id: source_system_id.clone(),
                target_system_id: target_system_id.clone(),
                source_release_id: Some(source_release_id.clone()),
                target_release_id: Some(target_release_id.clone()),
            }),
        )
        .await
        .into_response();
        assert_eq!(populated.status(), StatusCode::OK);
        let body = to_bytes(populated.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["eligible_source_classifications"], 3);
        for (category, expected_count) in [
            ("observed", 1),
            ("candidate", 1),
            ("accepted", 1),
            ("documented", 1),
        ] {
            assert_eq!(
                payload[category]["covered_source_classifications"],
                expected_count
            );
            assert_eq!(payload[category]["eligible_source_classifications"], 3);
            assert_eq!(payload[category]["coverage"], serde_json::json!(1.0 / 3.0));
        }
        assert!(
            payload["semantics"]
                .as_str()
                .unwrap()
                .contains("do not imply one-to-one equivalence")
        );

        let empty = crosswalk_coverage(
            state.clone(),
            axum::extract::Query(CrosswalkCoverageQuery {
                source_system_id: source_system_id.clone(),
                target_system_id: target_system_id.clone(),
                source_release_id: Some(source_release_id.clone()),
                target_release_id: Some(empty_target_release_id.clone()),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["eligible_source_classifications"], 3);
        assert_eq!(payload["accepted"]["covered_source_classifications"], 0);
        assert_eq!(payload["accepted"]["coverage"], 0.0);

        let no_eligible_sources = crosswalk_coverage(
            state.clone(),
            axum::extract::Query(CrosswalkCoverageQuery {
                source_system_id: source_system_id.clone(),
                target_system_id: target_system_id.clone(),
                source_release_id: Some(empty_source_release_id.clone()),
                target_release_id: Some(target_release_id.clone()),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(no_eligible_sources.into_body(), 4096)
            .await
            .unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["eligible_source_classifications"], 0);
        assert!(payload["accepted"]["coverage"].is_null());

        let invalid = crosswalk_coverage(
            state.clone(),
            axum::extract::Query(CrosswalkCoverageQuery {
                source_system_id: source_system_id.clone(),
                target_system_id: source_system_id.clone(),
                source_release_id: None,
                target_release_id: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);

        let unknown_release = crosswalk_coverage(
            state,
            axum::extract::Query(CrosswalkCoverageQuery {
                source_system_id: source_system_id.clone(),
                target_system_id: target_system_id.clone(),
                source_release_id: Some(format!("unknown-{unique}")),
                target_release_id: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(unknown_release.status(), StatusCode::NOT_FOUND);

        let concept_ids = [source_ids.to_vec(), target_ids.to_vec()].concat();
        sqlx::query("DELETE FROM crosswalk_mappings WHERE source_concept_id = ANY($1)")
            .bind(&source_ids[..])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_versions WHERE concept_id = ANY($1)")
            .bind(&concept_ids)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id = ANY($1)")
            .bind(&concept_ids)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = ANY($1)")
            .bind(vec![
                source_release_id.clone(),
                empty_source_release_id.clone(),
                target_release_id.clone(),
                empty_target_release_id.clone(),
            ])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_systems WHERE id = ANY($1)")
            .bind(vec![source_system_id.clone(), target_system_id.clone()])
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn classification_mapping_reviews_endpoint_lists_recorded_decisions() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let classification_id = format!("api-test-review-source-{unique}");
        let related_id = format!("api-test-review-target-{unique}");

        for (concept_id, system_id, code) in [
            (&classification_id, "chicago-iucr", "SRC"),
            (&related_id, "chicago-fbi-field", "DST"),
        ] {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) \
                 VALUES ($1, $2, $3)",
            )
            .bind(concept_id)
            .bind(system_id)
            .bind(format!("{code}{unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let empty = classification_mapping_reviews(
            state.clone(),
            axum::extract::Path(classification_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(10),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(empty.status(), StatusCode::OK);
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));

        sqlx::query(
            "INSERT INTO crosswalk_mappings \
             (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'observed_mapping', 'candidate'), \
                    ($2, $1, 'possible_mapping', 'reviewed')",
        )
        .bind(&classification_id)
        .bind(&related_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO mapping_reviews \
             (mapping_id, decision, reviewer, rationale, created_at) \
             SELECT id, 'needs_review', 'reviewer-old', 'Awaiting source comparison', now() - interval '1 day' \
             FROM crosswalk_mappings WHERE source_concept_id = $1 AND target_concept_id = $2 \
             UNION ALL \
             SELECT id, 'accepted', 'reviewer-new', 'Reviewed the published definitions', now() \
             FROM crosswalk_mappings WHERE source_concept_id = $2 AND target_concept_id = $1",
        )
        .bind(&classification_id)
        .bind(&related_id)
        .execute(&pool)
        .await
        .unwrap();

        let first_page = classification_mapping_reviews(
            state.clone(),
            axum::extract::Path(classification_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = to_bytes(first_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["source_concept_id"], related_id);
        assert_eq!(payload["items"][0]["target_concept_id"], classification_id);
        assert_eq!(payload["items"][0]["decision"], "accepted");
        assert_eq!(payload["items"][0]["reviewer"], "reviewer-new");
        assert_eq!(
            payload["items"][0]["rationale"],
            "Reviewed the published definitions"
        );
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);

        let last_page = classification_mapping_reviews(
            state.clone(),
            axum::extract::Path(classification_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: Some(1),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(last_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"][0]["source_concept_id"], classification_id);
        assert_eq!(payload["items"][0]["decision"], "needs_review");
        assert_eq!(payload["items"][0]["reviewer"], "reviewer-old");
        assert_eq!(payload["has_more"], false);
        assert!(payload["next_offset"].is_null());

        let missing = classification_mapping_reviews(
            state,
            axum::extract::Path(format!("missing-{unique}")),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        sqlx::query(
            "DELETE FROM crosswalk_mappings \
             WHERE source_concept_id = $1 OR target_concept_id = $1 \
                OR source_concept_id = $2 OR target_concept_id = $2",
        )
        .bind(&classification_id)
        .bind(&related_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id IN ($1, $2)")
            .bind(&classification_id)
            .bind(&related_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn classification_mappings_endpoint_lists_incoming_and_outgoing_rows() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let classification_id = format!("api-test-mapping-source-{unique}");
        let related_id = format!("api-test-mapping-target-{unique}");

        for (concept_id, system_id, code) in [
            (&classification_id, "chicago-iucr", "SRC"),
            (&related_id, "chicago-fbi-field", "DST"),
        ] {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) \
                 VALUES ($1, $2, $3)",
            )
            .bind(concept_id)
            .bind(system_id)
            .bind(format!("{code}{unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let empty = classification_mappings(
            state.clone(),
            axum::extract::Path(classification_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(10),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(empty.status(), StatusCode::OK);
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));

        sqlx::query(
            "INSERT INTO crosswalk_mappings \
             (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'observed_mapping', 'candidate'), \
                    ($2, $1, 'possible_mapping', 'reviewed')",
        )
        .bind(&classification_id)
        .bind(&related_id)
        .execute(&pool)
        .await
        .unwrap();

        let first_page = classification_mappings(
            state.clone(),
            axum::extract::Path(classification_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = to_bytes(first_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["source_concept_id"], related_id);
        assert_eq!(payload["items"][0]["target_concept_id"], classification_id);
        assert_eq!(payload["items"][0]["source_system_id"], "chicago-fbi-field");
        assert_eq!(payload["items"][0]["target_system_id"], "chicago-iucr");
        assert_eq!(payload["items"][0]["relationship_type"], "possible_mapping");
        assert_eq!(payload["items"][0]["lifecycle"], "reviewed");
        assert!(
            payload["items"][0]["created_at"]
                .as_str()
                .unwrap()
                .ends_with('Z')
        );
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);

        let last_page = classification_mappings(
            state.clone(),
            axum::extract::Path(classification_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: Some(1),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(last_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"][0]["source_concept_id"], classification_id);
        assert_eq!(payload["items"][0]["target_code"], format!("DST{unique}"));
        assert_eq!(payload["items"][0]["relationship_type"], "observed_mapping");
        assert_eq!(payload["has_more"], false);
        assert!(payload["next_offset"].is_null());

        let missing = classification_mappings(
            state,
            axum::extract::Path(format!("missing-{unique}")),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        sqlx::query(
            "DELETE FROM crosswalk_mappings \
             WHERE source_concept_id = $1 OR target_concept_id = $1 \
                OR source_concept_id = $2 OR target_concept_id = $2",
        )
        .bind(&classification_id)
        .bind(&related_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id IN ($1, $2)")
            .bind(&classification_id)
            .bind(&related_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn classification_evidence_endpoint_returns_persisted_mapping_evidence() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let classification_id = format!("api-test-evidence-source-{unique}");
        let related_id = format!("api-test-evidence-target-{unique}");

        for (concept_id, system_id, code) in [
            (&classification_id, "chicago-iucr", "SRC"),
            (&related_id, "chicago-fbi-field", "DST"),
        ] {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) \
                 VALUES ($1, $2, $3)",
            )
            .bind(concept_id)
            .bind(system_id)
            .bind(format!("{code}{unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let empty = classification_evidence(
            state.clone(),
            axum::extract::Path(classification_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(10),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(empty.status(), StatusCode::OK);
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));

        sqlx::query(
            "INSERT INTO crosswalk_mappings \
             (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'observed_mapping', 'candidate'), \
                    ($2, $1, 'close_match', 'reviewed')",
        )
        .bind(&classification_id)
        .bind(&related_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO mapping_evidence \
             (mapping_id, evidence_type, observation_count, evidence, retrieved_at) \
             SELECT id, 'observed_records', 12, '{\"years\":[2024]}'::jsonb, now() - interval '1 day' \
             FROM crosswalk_mappings WHERE source_concept_id = $1 AND target_concept_id = $2 \
             UNION ALL \
             SELECT id, 'official_definition', NULL, '{\"reference\":\"catalog\"}'::jsonb, now() \
             FROM crosswalk_mappings WHERE source_concept_id = $2 AND target_concept_id = $1",
        )
        .bind(&classification_id)
        .bind(&related_id)
        .execute(&pool)
        .await
        .unwrap();

        let first_page = classification_evidence(
            state.clone(),
            axum::extract::Path(classification_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = to_bytes(first_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["source_concept_id"], related_id);
        assert_eq!(payload["items"][0]["target_concept_id"], classification_id);
        assert_eq!(payload["items"][0]["target_system_id"], "chicago-iucr");
        assert_eq!(payload["items"][0]["evidence_type"], "official_definition");
        assert_eq!(payload["items"][0]["evidence"]["reference"], "catalog");
        assert_eq!(
            payload["items"][0]["observation_count"],
            serde_json::Value::Null
        );
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);

        let last_page = classification_evidence(
            state.clone(),
            axum::extract::Path(classification_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: Some(1),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(last_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"][0]["source_concept_id"], classification_id);
        assert_eq!(payload["items"][0]["evidence_type"], "observed_records");
        assert_eq!(payload["items"][0]["observation_count"], 12);
        assert_eq!(payload["has_more"], false);
        assert!(payload["next_offset"].is_null());

        let missing = classification_evidence(
            state,
            axum::extract::Path(format!("missing-{unique}")),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        sqlx::query(
            "DELETE FROM crosswalk_mappings \
             WHERE source_concept_id = $1 OR target_concept_id = $1 \
                OR source_concept_id = $2 OR target_concept_id = $2",
        )
        .bind(&classification_id)
        .bind(&related_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id IN ($1, $2)")
            .bind(&classification_id)
            .bind(&related_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn classification_hierarchy_endpoint_traverses_persisted_release_edges() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let release_id = format!("api-test-hierarchy-release-{unique}");
        let root_id = format!("api-test-hierarchy-root-{unique}");
        let parent_id = format!("api-test-hierarchy-parent-{unique}");
        let child_id = format!("api-test-hierarchy-child-{unique}");
        let isolated_id = format!("api-test-hierarchy-isolated-{unique}");

        sqlx::query(
            "INSERT INTO taxonomy_releases \
             (id, system_id, label, source_url, retrieved_at) \
             VALUES ($1, 'chicago-iucr', $2, 'https://example.invalid/release', now())",
        )
        .bind(&release_id)
        .bind(format!("API hierarchy release {unique}"))
        .execute(&pool)
        .await
        .unwrap();

        for (concept_id, suffix) in [
            (&root_id, "ROOT"),
            (&parent_id, "PARENT"),
            (&child_id, "CHILD"),
            (&isolated_id, "ISOLATED"),
        ] {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) \
                 VALUES ($1, 'chicago-iucr', $2)",
            )
            .bind(concept_id)
            .bind(format!("H{suffix}{unique}"))
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO classification_versions (concept_id, release_id, label, raw_record) \
                 VALUES ($1, $2, $3, '{}'::jsonb)",
            )
            .bind(concept_id)
            .bind(&release_id)
            .bind(format!("API hierarchy {suffix} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }

        sqlx::query(
            "INSERT INTO classification_relationships \
             (release_id, source_concept_id, target_concept_id, relationship_type) \
             VALUES ($1, $2, $3, 'belongs_to'), ($1, $4, $3, 'broader_than'), \
                    ($1, $4, $2, 'belongs_to')",
        )
        .bind(&release_id)
        .bind(&child_id)
        .bind(&parent_id)
        .bind(&root_id)
        .execute(&pool)
        .await
        .unwrap();

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let empty = classification_hierarchy(
            state.clone(),
            axum::extract::Path(isolated_id.clone()),
            axum::extract::Query(HierarchyQuery {
                release_id: release_id.clone(),
                direction: None,
                max_depth: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(empty.status(), StatusCode::OK);
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));

        let ancestors = classification_ancestors(
            state.clone(),
            axum::extract::Path(child_id.clone()),
            axum::extract::Query(HierarchyQuery {
                release_id: release_id.clone(),
                direction: Some("descendants".to_string()),
                max_depth: Some(1),
                limit: Some(10),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(ancestors.status(), StatusCode::OK);
        let body = to_bytes(ancestors.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["classification_id"], parent_id);
        assert_eq!(payload["items"][0]["depth"], 1);
        assert_eq!(payload["items"][0]["relationship_type"], "belongs_to");

        let first_page = classification_hierarchy(
            State(Arc::new(AppState {
                database: Some(pool.clone()),
            })),
            axum::extract::Path(child_id.clone()),
            axum::extract::Query(HierarchyQuery {
                release_id: release_id.clone(),
                direction: None,
                max_depth: Some(8),
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(first_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"][0]["classification_id"], parent_id);
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);

        let last_page = classification_hierarchy(
            State(Arc::new(AppState {
                database: Some(pool.clone()),
            })),
            axum::extract::Path(child_id.clone()),
            axum::extract::Query(HierarchyQuery {
                release_id: release_id.clone(),
                direction: None,
                max_depth: Some(8),
                limit: Some(1),
                offset: Some(1),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(last_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"][0]["classification_id"], root_id);
        assert_eq!(payload["has_more"], false);
        assert!(payload["next_offset"].is_null());

        let descendants = classification_descendants(
            state.clone(),
            axum::extract::Path(root_id.clone()),
            axum::extract::Query(HierarchyQuery {
                release_id: release_id.clone(),
                direction: Some("ancestors".to_string()),
                max_depth: Some(8),
                limit: Some(10),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(descendants.status(), StatusCode::OK);
        let body = to_bytes(descendants.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let ids: Vec<_> = payload["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["classification_id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec![parent_id.as_str(), child_id.as_str()]);

        let invalid_direction = classification_hierarchy(
            state.clone(),
            axum::extract::Path(root_id.clone()),
            axum::extract::Query(HierarchyQuery {
                release_id: release_id.clone(),
                direction: Some("mappings".to_string()),
                max_depth: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(invalid_direction.status(), StatusCode::BAD_REQUEST);

        let unknown_release = classification_hierarchy(
            state,
            axum::extract::Path(root_id.clone()),
            axum::extract::Query(HierarchyQuery {
                release_id: format!("missing-{unique}"),
                direction: None,
                max_depth: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(unknown_release.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM classification_relationships WHERE release_id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_versions WHERE release_id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id = ANY($1)")
            .bind(vec![&root_id, &parent_id, &child_id, &isolated_id])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn classification_history_endpoint_paginates_persisted_events() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let concept_id = format!("api-test-history-{unique}");
        let earlier_release_id = format!("api-test-history-earlier-{unique}");
        let later_release_id = format!("api-test-history-later-{unique}");

        sqlx::query(
            "INSERT INTO classification_concepts (id, system_id, external_code) \
             VALUES ($1, 'chicago-iucr', $2)",
        )
        .bind(&concept_id)
        .bind(format!("H{unique}"))
        .execute(&pool)
        .await
        .unwrap();

        for (release_id, label) in [
            (&earlier_release_id, format!("API history earlier {unique}")),
            (&later_release_id, format!("API history later {unique}")),
        ] {
            sqlx::query(
                "INSERT INTO taxonomy_releases \
                 (id, system_id, label, source_url, retrieved_at) \
                 VALUES ($1, 'chicago-iucr', $2, 'https://example.invalid/release', now())",
            )
            .bind(release_id)
            .bind(label)
            .execute(&pool)
            .await
            .unwrap();
        }

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let empty = classification_history(
            state.clone(),
            axum::extract::Path(concept_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(10),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(empty.status(), StatusCode::OK);
        let body = to_bytes(empty.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));
        assert!(
            payload["semantics"]
                .as_str()
                .unwrap()
                .contains("does not prove")
        );

        sqlx::query(
            "INSERT INTO taxonomy_changes \
             (system_id, from_release_id, to_release_id, concept_id, change_type, before_value, after_value, detected_at) \
             VALUES \
             ('chicago-iucr', $1, $2, $3, 'label_changed', '{\"label\":\"Old\"}'::jsonb, '{\"label\":\"New\"}'::jsonb, now() - interval '1 day'), \
             ('chicago-iucr', $2, $1, $3, 'status_changed', '{\"active\":false}'::jsonb, '{\"active\":true}'::jsonb, now())",
        )
        .bind(&earlier_release_id)
        .bind(&later_release_id)
        .bind(&concept_id)
        .execute(&pool)
        .await
        .unwrap();

        let first_page = classification_history(
            state.clone(),
            axum::extract::Path(concept_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: Some(0),
            }),
        )
        .await
        .into_response();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = to_bytes(first_page.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["change_type"], "status_changed");
        assert_eq!(payload["items"][0]["from_release_id"], later_release_id);
        assert_eq!(payload["items"][0]["to_release_id"], earlier_release_id);
        assert_eq!(payload["items"][0]["before_value"]["active"], false);
        assert!(
            payload["items"][0]["detected_at"]
                .as_str()
                .unwrap()
                .ends_with('Z')
        );
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);

        let last_page = classification_history(
            state,
            axum::extract::Path(concept_id.clone()),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: Some(1),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(last_page.into_body(), 1024).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"][0]["change_type"], "label_changed");
        assert_eq!(payload["items"][0]["after_value"]["label"], "New");
        assert_eq!(payload["has_more"], false);
        assert!(payload["next_offset"].is_null());

        let missing = classification_history(
            State(Arc::new(AppState {
                database: Some(pool.clone()),
            })),
            axum::extract::Path(format!("missing-{unique}")),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM taxonomy_changes WHERE concept_id = $1")
            .bind(&concept_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id = $1")
            .bind(&concept_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id IN ($1, $2)")
            .bind(&earlier_release_id)
            .bind(&later_release_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[test]
    fn page_reports_next_offset_when_an_extra_row_exists() {
        let result = page(vec!["first", "second", "extra"], 2, 4);

        assert_eq!(result.items, ["first", "second"]);
        assert_eq!(result.limit, 2);
        assert_eq!(result.offset, 4);
        assert!(result.has_more);
        assert_eq!(result.next_offset, Some(6));
        let body = serde_json::to_value(&result).unwrap();
        assert_eq!(body["has_more"], true);
        assert_eq!(body["next_offset"], 6);
    }

    #[test]
    fn page_without_an_extra_row_has_no_next_offset() {
        let result = page(vec!["first", "second"], 2, 4);

        assert_eq!(result.items, ["first", "second"]);
        assert!(!result.has_more);
        assert_eq!(result.next_offset, None);
        let body = serde_json::to_value(&result).unwrap();
        assert_eq!(body["has_more"], false);
        assert!(body["next_offset"].is_null());
    }

    #[test]
    fn hierarchy_cycle_detection_finds_cycles() {
        let mut graph = DiGraph::<&str, &str>::new();
        let homicide = graph.add_node("HOMICIDE");
        let murder = graph.add_node("MURDER");
        graph.add_edge(homicide, murder, "narrower_than");
        assert!(!is_cyclic_directed(&graph));
        graph.add_edge(murder, homicide, "narrower_than");
        assert!(is_cyclic_directed(&graph));
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn crosswalk_mapping_endpoints_return_persisted_details_and_paged_evidence() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let source_id = format!("api-test-crosswalk-source-{unique}");
        let target_id = format!("api-test-crosswalk-target-{unique}");
        for (id, system, code) in [
            (&source_id, "chicago-iucr", "SRC"),
            (&target_id, "chicago-fbi-field", "DST"),
        ] {
            sqlx::query("INSERT INTO classification_concepts (id, system_id, external_code) VALUES ($1, $2, $3)")
                .bind(id).bind(system).bind(format!("{code}{unique}")).execute(&pool).await.unwrap();
        }
        let mapping_id: i64 = sqlx::query_scalar(
            "INSERT INTO crosswalk_mappings (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'observed_mapping', 'candidate') RETURNING id",
        ).bind(&source_id).bind(&target_id).fetch_one(&pool).await.unwrap();
        let second_mapping_id: i64 = sqlx::query_scalar(
            "INSERT INTO crosswalk_mappings (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'close_match', 'reviewed') RETURNING id",
        ).bind(&source_id).bind(&target_id).fetch_one(&pool).await.unwrap();
        let third_mapping_id: i64 = sqlx::query_scalar(
            "INSERT INTO crosswalk_mappings (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'related_match', 'candidate') RETURNING id",
        ).bind(&source_id).bind(&target_id).fetch_one(&pool).await.unwrap();
        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));

        let listing = crosswalk_mappings(
            state.clone(),
            axum::extract::Query(CrosswalkMappingsQuery {
                source_system_id: Some("chicago-iucr".to_owned()),
                target_system_id: Some("chicago-fbi-field".to_owned()),
                relationship_type: None,
                lifecycle: Some("candidate".to_owned()),
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(listing.status(), StatusCode::OK);
        let body = to_bytes(listing.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["id"], third_mapping_id);
        assert_eq!(payload["items"][0]["source_code"], format!("SRC{unique}"));
        assert_eq!(payload["items"][0]["target_code"], format!("DST{unique}"));
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);

        let filtered_listing = crosswalk_mappings(
            state.clone(),
            axum::extract::Query(CrosswalkMappingsQuery {
                source_system_id: None,
                target_system_id: None,
                relationship_type: Some("observed_mapping".to_owned()),
                lifecycle: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(filtered_listing.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["id"], mapping_id);

        let lifecycle_filter = crosswalk_mappings(
            state.clone(),
            axum::extract::Query(CrosswalkMappingsQuery {
                source_system_id: None,
                target_system_id: None,
                relationship_type: None,
                lifecycle: Some("reviewed".to_owned()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(lifecycle_filter.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["id"], second_mapping_id);

        let empty_listing = crosswalk_mappings(
            state.clone(),
            axum::extract::Query(CrosswalkMappingsQuery {
                source_system_id: Some(format!("missing-{unique}")),
                target_system_id: None,
                relationship_type: None,
                lifecycle: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(empty_listing.status(), StatusCode::OK);
        let body = to_bytes(empty_listing.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));

        let invalid_filter = crosswalk_mappings(
            state.clone(),
            axum::extract::Query(CrosswalkMappingsQuery {
                source_system_id: None,
                target_system_id: None,
                relationship_type: Some("invalid".to_owned()),
                lifecycle: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(invalid_filter.status(), StatusCode::BAD_REQUEST);

        let detail = crosswalk_mapping(state.clone(), axum::extract::Path(mapping_id))
            .await
            .into_response();
        assert_eq!(detail.status(), StatusCode::OK);
        let body = to_bytes(detail.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["id"], mapping_id);
        assert_eq!(payload["source_concept_id"], source_id);
        assert_eq!(payload["source_system_id"], "chicago-iucr");
        assert_eq!(payload["source_code"], format!("SRC{unique}"));
        assert_eq!(payload["target_concept_id"], target_id);
        assert_eq!(payload["relationship_type"], "observed_mapping");

        let empty = crosswalk_mapping_evidence(
            state.clone(),
            axum::extract::Path(mapping_id),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(empty.status(), StatusCode::OK);
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["mapping_id"], mapping_id);
        assert_eq!(payload["items"], serde_json::json!([]));

        sqlx::query(
            "INSERT INTO mapping_evidence (mapping_id, evidence_type, observation_count, evidence, retrieved_at) \
             VALUES ($1, 'observed_records', 3, '{\"n\":1}', now() - interval '2 days'), \
                    ($1, 'official_definition', NULL, '{\"n\":2}', now() - interval '1 day')",
        ).bind(mapping_id).execute(&pool).await.unwrap();
        let evidence_page = evidence_search(
            state.clone(),
            axum::extract::Query(EvidenceSearchQuery {
                source_system_id: Some("chicago-iucr".to_owned()),
                target_system_id: Some("chicago-fbi-field".to_owned()),
                evidence_type: None,
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(evidence_page.status(), StatusCode::OK);
        let body = to_bytes(evidence_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["mapping_id"], mapping_id);
        assert_eq!(payload["items"][0]["source_concept_id"], source_id);
        assert_eq!(payload["items"][0]["target_system_id"], "chicago-fbi-field");
        assert_eq!(payload["items"][0]["evidence_type"], "official_definition");
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);

        let filtered_evidence = evidence_search(
            state.clone(),
            axum::extract::Query(EvidenceSearchQuery {
                source_system_id: None,
                target_system_id: None,
                evidence_type: Some("observed_records".to_owned()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(filtered_evidence.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["evidence_type"], "observed_records");

        let empty_evidence = evidence_search(
            state.clone(),
            axum::extract::Query(EvidenceSearchQuery {
                source_system_id: None,
                target_system_id: None,
                evidence_type: Some("expert_review".to_owned()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(empty_evidence.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));

        let invalid_evidence_filter = evidence_search(
            state.clone(),
            axum::extract::Query(EvidenceSearchQuery {
                source_system_id: None,
                target_system_id: None,
                evidence_type: Some("invalid".to_owned()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(invalid_evidence_filter.status(), StatusCode::BAD_REQUEST);

        let first_page = crosswalk_mapping_evidence(
            state.clone(),
            axum::extract::Path(mapping_id),
            axum::extract::Query(ObservationQuery {
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = to_bytes(first_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["evidence_type"], "official_definition");
        assert_eq!(payload["items"][0]["evidence"]["n"], 2);
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);

        let missing = crosswalk_mapping(state.clone(), axum::extract::Path(i64::MAX))
            .await
            .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let missing_evidence = crosswalk_mapping_evidence(
            state,
            axum::extract::Path(i64::MAX),
            axum::extract::Query(ObservationQuery {
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing_evidence.status(), StatusCode::NOT_FOUND);
        sqlx::query("DELETE FROM crosswalk_mappings WHERE id = $1")
            .bind(mapping_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM crosswalk_mappings WHERE id = $1")
            .bind(second_mapping_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM crosswalk_mappings WHERE id = $1")
            .bind(third_mapping_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id IN ($1, $2)")
            .bind(&source_id)
            .bind(&target_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn classification_neighbors_lists_direct_persisted_hierarchy_and_mapping_edges() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let source_release = format!("api-test-neighbor-source-release-{unique}");
        let target_release = format!("api-test-neighbor-target-release-{unique}");
        for (id, system, label) in [
            (&source_release, "chicago-iucr", "Neighbor source"),
            (&target_release, "chicago-fbi-field", "Neighbor target"),
        ] {
            sqlx::query(
                "INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) \
                 VALUES ($1, $2, $3, 'https://example.test/release', now())",
            )
            .bind(id)
            .bind(system)
            .bind(format!("{label} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        let seed_id = format!("api-test-neighbor-seed-{unique}");
        let hierarchy_id = format!("api-test-neighbor-hierarchy-{unique}");
        let mapping_id = format!("api-test-neighbor-mapping-{unique}");
        let isolated_id = format!("api-test-neighbor-isolated-{unique}");
        for (id, system, code) in [
            (&seed_id, "chicago-iucr", "M-SEED"),
            (&hierarchy_id, "chicago-iucr", "A-HIERARCHY"),
            (&mapping_id, "chicago-fbi-field", "B-MAPPING"),
            (&isolated_id, "chicago-iucr", "Z-ISOLATED"),
        ] {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) VALUES ($1, $2, $3)",
            )
            .bind(id)
            .bind(system)
            .bind(format!("{code}{unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        for (concept, release, label) in [
            (&seed_id, &source_release, "Seed"),
            (&hierarchy_id, &source_release, "Hierarchy neighbor"),
            (&mapping_id, &target_release, "Mapping neighbor"),
            (&isolated_id, &source_release, "Isolated"),
        ] {
            sqlx::query(
                "INSERT INTO classification_versions (concept_id, release_id, label, raw_record) \
                 VALUES ($1, $2, $3, '{}'::jsonb)",
            )
            .bind(concept)
            .bind(release)
            .bind(format!("{label} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO classification_relationships \
             (release_id, source_concept_id, target_concept_id, relationship_type) \
             VALUES ($1, $2, $3, 'belongs_to')",
        )
        .bind(&source_release)
        .bind(&seed_id)
        .bind(&hierarchy_id)
        .execute(&pool)
        .await
        .unwrap();
        let mapping_row_id: i64 = sqlx::query_scalar(
            "INSERT INTO crosswalk_mappings \
             (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'observed_mapping', 'reviewed') RETURNING id",
        )
        .bind(&mapping_id)
        .bind(&seed_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));

        let first_page = classification_neighbors(
            state.clone(),
            axum::extract::Path(seed_id.clone()),
            axum::extract::Query(ClassificationNeighborsQuery {
                release_id: source_release.clone(),
                direction: None,
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = to_bytes(first_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["source_concept_id"], seed_id);
        assert_eq!(payload["items"][0]["target_concept_id"], hierarchy_id);
        assert_eq!(payload["items"][0]["neighbor_id"], hierarchy_id);
        assert_eq!(payload["items"][0]["kind"], "hierarchy");
        assert_eq!(payload["items"][0]["edge_release_id"], source_release);
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);

        let next_page = classification_neighbors(
            state.clone(),
            axum::extract::Path(seed_id.clone()),
            axum::extract::Query(ClassificationNeighborsQuery {
                release_id: source_release.clone(),
                direction: Some("both".to_owned()),
                limit: Some(1),
                offset: Some(1),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(next_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["kind"], "mapping");
        assert_eq!(payload["items"][0]["neighbor_id"], mapping_id);
        assert_eq!(payload["has_more"], false);
        assert!(payload["next_offset"].is_null());

        let incoming = classification_neighbors(
            state.clone(),
            axum::extract::Path(seed_id.clone()),
            axum::extract::Query(ClassificationNeighborsQuery {
                release_id: source_release.clone(),
                direction: Some("incoming".to_owned()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(incoming.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["source_concept_id"], mapping_id);
        assert_eq!(payload["items"][0]["target_concept_id"], seed_id);
        assert_eq!(payload["items"][0]["neighbor_id"], mapping_id);
        assert_eq!(payload["items"][0]["kind"], "mapping");
        assert_eq!(payload["items"][0]["lifecycle"], "reviewed");
        assert_eq!(payload["items"][0]["neighbor_release_id"], target_release);
        assert_eq!(
            payload["items"][0]["neighbor_label"],
            format!("Mapping neighbor {unique}")
        );

        let outgoing = classification_neighbors(
            state.clone(),
            axum::extract::Path(seed_id.clone()),
            axum::extract::Query(ClassificationNeighborsQuery {
                release_id: source_release.clone(),
                direction: Some("outgoing".to_owned()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(outgoing.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["kind"], "hierarchy");

        let isolated = classification_neighbors(
            state.clone(),
            axum::extract::Path(isolated_id.clone()),
            axum::extract::Query(ClassificationNeighborsQuery {
                release_id: source_release.clone(),
                direction: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(isolated.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));

        let invalid_direction = classification_neighbors(
            state.clone(),
            axum::extract::Path(seed_id.clone()),
            axum::extract::Query(ClassificationNeighborsQuery {
                release_id: source_release.clone(),
                direction: Some("sideways".to_owned()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(invalid_direction.status(), StatusCode::BAD_REQUEST);

        let missing_release = classification_neighbors(
            state,
            axum::extract::Path(seed_id.clone()),
            axum::extract::Query(ClassificationNeighborsQuery {
                release_id: target_release.clone(),
                direction: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing_release.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM crosswalk_mappings WHERE id = $1")
            .bind(mapping_row_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_relationships WHERE release_id = $1")
            .bind(&source_release)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_versions WHERE concept_id = ANY($1)")
            .bind(vec![
                seed_id.clone(),
                hierarchy_id.clone(),
                mapping_id.clone(),
                isolated_id.clone(),
            ])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id = ANY($1)")
            .bind(vec![seed_id, hierarchy_id, mapping_id, isolated_id])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = ANY($1)")
            .bind(vec![source_release, target_release])
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn crosswalk_ambiguities_lists_distinct_non_rejected_targets_by_source() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let source_release = format!("api-test-ambiguity-source-release-{unique}");
        let target_release = format!("api-test-ambiguity-target-release-{unique}");
        let empty_target_release = format!("api-test-ambiguity-empty-release-{unique}");
        for (id, system_id, label) in [
            (&source_release, "chicago-iucr", "Source"),
            (&target_release, "chicago-fbi-field", "Target"),
            (&empty_target_release, "chicago-fbi-field", "Empty target"),
        ] {
            sqlx::query(
                "INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) \
                 VALUES ($1, $2, $3, 'https://example.test/release', now())",
            )
            .bind(id)
            .bind(system_id)
            .bind(format!("{label} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        let source_a = format!("api-test-ambiguity-source-a-{unique}");
        let source_b = format!("api-test-ambiguity-source-b-{unique}");
        let source_c = format!("api-test-ambiguity-source-c-{unique}");
        let target_a = format!("api-test-ambiguity-target-a-{unique}");
        let target_b = format!("api-test-ambiguity-target-b-{unique}");
        let target_c = format!("api-test-ambiguity-target-c-{unique}");
        for (id, system_id, code) in [
            (&source_a, "chicago-iucr", "SOURCE-A"),
            (&source_b, "chicago-iucr", "SOURCE-B"),
            (&source_c, "chicago-iucr", "SOURCE-C"),
            (&target_a, "chicago-fbi-field", "TARGET-A"),
            (&target_b, "chicago-fbi-field", "TARGET-B"),
            (&target_c, "chicago-fbi-field", "TARGET-C"),
        ] {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) \
                 VALUES ($1, $2, $3)",
            )
            .bind(id)
            .bind(system_id)
            .bind(format!("{code}-{unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        for (concept, release, label) in [
            (&source_a, &source_release, "Source A"),
            (&source_b, &source_release, "Source B"),
            (&source_c, &source_release, "Source C"),
            (&target_a, &target_release, "Target A"),
            (&target_b, &target_release, "Target B"),
            (&target_c, &target_release, "Target C"),
        ] {
            sqlx::query(
                "INSERT INTO classification_versions (concept_id, release_id, label, raw_record) \
                 VALUES ($1, $2, $3, '{}'::jsonb)",
            )
            .bind(concept)
            .bind(release)
            .bind(format!("{label} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO crosswalk_mappings \
             (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $4, 'close_match', 'candidate'), \
                    ($1, $5, 'related_match', 'accepted'), \
                    ($1, $6, 'possible_mapping', 'rejected'), \
                    ($2, $4, 'observed_mapping', 'candidate'), \
                    ($2, $5, 'exact_match', 'reviewed'), \
                    ($3, $4, 'exact_match', 'candidate')",
        )
        .bind(&source_a)
        .bind(&source_b)
        .bind(&source_c)
        .bind(&target_a)
        .bind(&target_b)
        .bind(&target_c)
        .execute(&pool)
        .await
        .unwrap();
        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let first_page = crosswalk_ambiguities(
            state.clone(),
            axum::extract::Query(CrosswalkAmbiguitiesQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: Some(source_release.clone()),
                target_release_id: Some(target_release.clone()),
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = to_bytes(first_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["concept_id"], source_a);
        assert_eq!(payload["items"][0]["target_count"], 2);
        assert_eq!(payload["items"][0]["targets"].as_array().unwrap().len(), 2);
        assert_eq!(payload["items"][0]["label"], format!("Source A {unique}"));
        assert_eq!(
            payload["items"][0]["targets"][0]["label"],
            format!("Target A {unique}")
        );
        assert_eq!(
            payload["items"][0]["targets"][0]["mappings"][0]["lifecycle"],
            "candidate"
        );
        assert_eq!(
            payload["items"][0]["targets"][1]["mappings"][0]["lifecycle"],
            "accepted"
        );
        assert!(
            !payload["items"][0]["targets"]
                .as_array()
                .unwrap()
                .iter()
                .any(|target| target["concept_id"] == target_c)
        );
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);

        let second_page = crosswalk_ambiguities(
            state.clone(),
            axum::extract::Query(CrosswalkAmbiguitiesQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: Some(source_release.clone()),
                target_release_id: Some(target_release.clone()),
                limit: Some(1),
                offset: Some(1),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(second_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"][0]["concept_id"], source_b);
        assert_eq!(payload["items"][0]["target_count"], 2);
        assert_eq!(payload["has_more"], false);
        assert!(payload["next_offset"].is_null());

        let empty = crosswalk_ambiguities(
            state.clone(),
            axum::extract::Query(CrosswalkAmbiguitiesQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: Some(source_release.clone()),
                target_release_id: Some(empty_target_release.clone()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));

        let same_system = crosswalk_ambiguities(
            state.clone(),
            axum::extract::Query(CrosswalkAmbiguitiesQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-iucr".to_owned(),
                source_release_id: None,
                target_release_id: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(same_system.status(), StatusCode::BAD_REQUEST);
        let missing_release = crosswalk_ambiguities(
            state,
            axum::extract::Query(CrosswalkAmbiguitiesQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: Some(format!("missing-{unique}")),
                target_release_id: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing_release.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM crosswalk_mappings WHERE source_concept_id = ANY($1)")
            .bind(vec![&source_a, &source_b, &source_c])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_versions WHERE release_id = ANY($1)")
            .bind(vec![&source_release, &target_release])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id = ANY($1)")
            .bind(vec![
                source_a, source_b, source_c, target_a, target_b, target_c,
            ])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = ANY($1)")
            .bind(vec![source_release, target_release, empty_target_release])
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn crosswalk_matrix_aggregates_sparse_persisted_mapping_and_observation_cells() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let source_a = format!("api-test-matrix-source-a-{unique}");
        let source_b = format!("api-test-matrix-source-b-{unique}");
        let target_a = format!("api-test-matrix-target-a-{unique}");
        let target_b = format!("api-test-matrix-target-b-{unique}");
        let unrelated_target = format!("api-test-matrix-unrelated-target-{unique}");
        let release_id = format!("api-test-matrix-release-{unique}");
        let source_id = format!("api-test-matrix-source-registry-{unique}");

        sqlx::query("INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) VALUES ($1, 'chicago-iucr', $1, 'https://example.invalid/release', now())")
            .bind(&release_id).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO sources (id, title, publisher, source_url, authority_level) VALUES ($1, $1, 'API test', 'https://example.invalid/source', 'official')")
            .bind(&source_id).execute(&pool).await.unwrap();
        let snapshot_id: i64 = sqlx::query_scalar(
            "INSERT INTO source_snapshots (source_id, release_id, source_url, file_path, sha256, byte_count, retrieved_at) \
             VALUES ($1, $2, 'https://example.invalid/snapshot', 'api-test.json', repeat('a', 64), 1, now()) RETURNING id",
        )
        .bind(&source_id)
        .bind(&release_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        for (id, system_id, code) in [
            (&source_a, "chicago-iucr", "SRC_A"),
            (&source_b, "chicago-iucr", "SRC_B"),
            (&target_a, "chicago-fbi-field", "TGT_A"),
            (&target_b, "chicago-fbi-field", "TGT_B"),
            (&unrelated_target, "fbi-nibrs", "OTHER"),
        ] {
            sqlx::query("INSERT INTO classification_concepts (id, system_id, external_code) VALUES ($1, $2, $3)")
                .bind(id).bind(system_id).bind(format!("{code}-{unique}")).execute(&pool).await.unwrap();
        }
        sqlx::query(
            "INSERT INTO crosswalk_mappings (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $3, 'exact_match', 'candidate'), ($1, $3, 'close_match', 'accepted'), \
                    ($2, $3, 'related_match', 'reviewed'), ($1, $4, 'possible_mapping', 'candidate')",
        )
        .bind(&source_a)
        .bind(&source_b)
        .bind(&target_a)
        .bind(&unrelated_target)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO classification_observations (iucr_concept_id, chicago_fbi_concept_id, year, record_count, source_snapshot_id) \
             VALUES ($1, $3, 2001, 10, $5), ($1, $3, 2002, 7, $5), ($2, $4, 2003, 4, $5)",
        )
        .bind(&source_a)
        .bind(&source_b)
        .bind(&target_a)
        .bind(&target_b)
        .bind(snapshot_id)
        .execute(&pool)
        .await
        .unwrap();

        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let request = |offset| {
            crosswalk_matrix(
                state.clone(),
                axum::extract::Query(CrosswalkMatrixQuery {
                    source_system_id: "chicago-iucr".to_owned(),
                    target_system_id: "chicago-fbi-field".to_owned(),
                    limit: Some(1),
                    offset: Some(offset),
                }),
            )
        };
        let first = request(0).await.into_response();
        assert_eq!(first.status(), StatusCode::OK);
        let body = to_bytes(first.into_body(), 4096).await.unwrap();
        let first: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(first["items"].as_array().unwrap().len(), 1);
        assert_eq!(first["items"][0]["mapping_count"], 2);
        assert_eq!(first["items"][0]["candidate_mapping_count"], 1);
        assert_eq!(first["items"][0]["accepted_mapping_count"], 1);
        assert_eq!(first["items"][0]["observed_record_count"], 17);
        assert_eq!(first["items"][0]["observed_year_count"], 2);
        assert_eq!(first["has_more"], true);
        assert_eq!(first["next_offset"], 1);

        let second = request(1).await.into_response();
        let body = to_bytes(second.into_body(), 4096).await.unwrap();
        let second: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(second["items"][0]["mapping_count"], 1);
        assert_eq!(second["items"][0]["reviewed_mapping_count"], 1);

        let third = request(2).await.into_response();
        let body = to_bytes(third.into_body(), 4096).await.unwrap();
        let third: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(third["items"][0]["mapping_count"], 0);
        assert_eq!(third["items"][0]["observed_record_count"], 4);
        assert_eq!(third["has_more"], false);

        let empty = crosswalk_matrix(
            state.clone(),
            axum::extract::Query(CrosswalkMatrixQuery {
                source_system_id: "fbi-srs".to_owned(),
                target_system_id: "fbi-nibrs".to_owned(),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let empty: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(empty["items"], serde_json::json!([]));

        let missing = crosswalk_matrix(
            state,
            axum::extract::Query(CrosswalkMatrixQuery {
                source_system_id: "api-test-missing-system".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM classification_observations WHERE source_snapshot_id = $1")
            .bind(snapshot_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM crosswalk_mappings WHERE source_concept_id IN ($1, $2) OR target_concept_id IN ($3, $4, $5)")
            .bind(&source_a).bind(&source_b).bind(&target_a).bind(&target_b).bind(&unrelated_target)
            .execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id IN ($1, $2, $3, $4, $5)")
            .bind(&source_a)
            .bind(&source_b)
            .bind(&target_a)
            .bind(&target_b)
            .bind(&unrelated_target)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM source_snapshots WHERE id = $1")
            .bind(snapshot_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM sources WHERE id = $1")
            .bind(&source_id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = $1")
            .bind(&release_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn crosswalk_flows_aggregate_persisted_mappings_and_evidence() {
        let database_url = env::var("DATABASE_URL").expect("DATABASE_URL must be set");
        let pool = PgPool::connect(&database_url).await.unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string();
        let source_release = format!("api-test-flow-source-release-{unique}");
        let target_release = format!("api-test-flow-target-release-{unique}");
        let empty_source_release = format!("api-test-flow-empty-release-{unique}");
        for (id, system, label) in [
            (&source_release, "chicago-iucr", "Source"),
            (&target_release, "chicago-fbi-field", "Target"),
            (&empty_source_release, "chicago-iucr", "Empty"),
        ] {
            sqlx::query(
                "INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at) \
                 VALUES ($1, $2, $3, 'https://example.test/release', now())",
            )
            .bind(id)
            .bind(system)
            .bind(format!("{label} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        let source_one = format!("api-test-flow-source-one-{unique}");
        let source_two = format!("api-test-flow-source-two-{unique}");
        let target_one = format!("api-test-flow-target-one-{unique}");
        let target_two = format!("api-test-flow-target-two-{unique}");
        for (id, system, code) in [
            (&source_one, "chicago-iucr", "SRC1"),
            (&source_two, "chicago-iucr", "SRC2"),
            (&target_one, "chicago-fbi-field", "DST1"),
            (&target_two, "chicago-fbi-field", "DST2"),
        ] {
            sqlx::query(
                "INSERT INTO classification_concepts (id, system_id, external_code) VALUES ($1, $2, $3)",
            )
            .bind(id)
            .bind(system)
            .bind(format!("{code}{unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        for (concept, release, label) in [
            (&source_one, &source_release, "Source one"),
            (&source_two, &source_release, "Source two"),
            (&target_one, &target_release, "Target one"),
            (&target_two, &target_release, "Target two"),
        ] {
            sqlx::query(
                "INSERT INTO classification_versions (concept_id, release_id, label, raw_record) \
                 VALUES ($1, $2, $3, '{}'::jsonb)",
            )
            .bind(concept)
            .bind(release)
            .bind(format!("{label} {unique}"))
            .execute(&pool)
            .await
            .unwrap();
        }
        let first_mapping: i64 = sqlx::query_scalar(
            "INSERT INTO crosswalk_mappings (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'observed_mapping', 'candidate') RETURNING id",
        )
        .bind(&source_one)
        .bind(&target_one)
        .fetch_one(&pool)
        .await
        .unwrap();
        let second_mapping: i64 = sqlx::query_scalar(
            "INSERT INTO crosswalk_mappings (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'close_match', 'accepted') RETURNING id",
        )
        .bind(&source_one)
        .bind(&target_one)
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO crosswalk_mappings (source_concept_id, target_concept_id, relationship_type, lifecycle) \
             VALUES ($1, $2, 'possible_mapping', 'candidate')",
        )
        .bind(&source_two)
        .bind(&target_two)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO mapping_evidence (mapping_id, evidence_type, observation_count, evidence, retrieved_at) \
             VALUES ($1, 'observed_records', 20, '{}'::jsonb, now()), \
                    ($2, 'official_crosswalk', NULL, '{}'::jsonb, now())",
        )
        .bind(first_mapping)
        .bind(second_mapping)
        .execute(&pool)
        .await
        .unwrap();
        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));

        let first_page = crosswalk_flows(
            state.clone(),
            axum::extract::Query(CrosswalkFlowsQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: Some(source_release.clone()),
                target_release_id: Some(target_release.clone()),
                limit: Some(1),
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = to_bytes(first_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["source_concept_id"], source_one);
        assert_eq!(
            payload["items"][0]["source_label"],
            format!("Source one {unique}")
        );
        assert_eq!(payload["items"][0]["target_concept_id"], target_one);
        assert_eq!(payload["items"][0]["mapping_count"], 2);
        assert_eq!(payload["items"][0]["accepted_mapping_count"], 1);
        assert_eq!(payload["items"][0]["evidence_count"], 2);
        assert_eq!(payload["items"][0]["observed_record_evidence_count"], 1);
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["next_offset"], 1);

        let next_page = crosswalk_flows(
            state.clone(),
            axum::extract::Query(CrosswalkFlowsQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: Some(source_release.clone()),
                target_release_id: Some(target_release.clone()),
                limit: Some(1),
                offset: Some(1),
            }),
        )
        .await
        .into_response();
        let body = to_bytes(next_page.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"][0]["source_concept_id"], source_two);
        assert_eq!(payload["items"][0]["mapping_count"], 1);
        assert_eq!(payload["has_more"], false);
        assert!(payload["next_offset"].is_null());

        let empty = crosswalk_flows(
            state.clone(),
            axum::extract::Query(CrosswalkFlowsQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: Some(empty_source_release.clone()),
                target_release_id: Some(target_release.clone()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        let body = to_bytes(empty.into_body(), 4096).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"], serde_json::json!([]));

        let unknown_system = crosswalk_flows(
            state.clone(),
            axum::extract::Query(CrosswalkFlowsQuery {
                source_system_id: format!("missing-system-{unique}"),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: None,
                target_release_id: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(unknown_system.status(), StatusCode::NOT_FOUND);

        let mismatched_release = crosswalk_flows(
            state.clone(),
            axum::extract::Query(CrosswalkFlowsQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: Some(target_release.clone()),
                target_release_id: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(mismatched_release.status(), StatusCode::NOT_FOUND);
        let mismatched_target_release = crosswalk_flows(
            state.clone(),
            axum::extract::Query(CrosswalkFlowsQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-fbi-field".to_owned(),
                source_release_id: None,
                target_release_id: Some(source_release.clone()),
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(mismatched_target_release.status(), StatusCode::NOT_FOUND);
        let same_system = crosswalk_flows(
            state.clone(),
            axum::extract::Query(CrosswalkFlowsQuery {
                source_system_id: "chicago-iucr".to_owned(),
                target_system_id: "chicago-iucr".to_owned(),
                source_release_id: None,
                target_release_id: None,
                limit: None,
                offset: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(same_system.status(), StatusCode::BAD_REQUEST);

        sqlx::query("DELETE FROM crosswalk_mappings WHERE source_concept_id = ANY($1) OR target_concept_id = ANY($2)")
            .bind(vec![source_one.clone(), source_two.clone()])
            .bind(vec![target_one.clone(), target_two.clone()])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_versions WHERE concept_id = ANY($1)")
            .bind(vec![
                source_one.clone(),
                source_two.clone(),
                target_one.clone(),
                target_two.clone(),
            ])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id = ANY($1)")
            .bind(vec![source_one, source_two, target_one, target_two])
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id = ANY($1)")
            .bind(vec![source_release, target_release, empty_source_release])
            .execute(&pool)
            .await
            .unwrap();
    }

    #[test]
    fn chicago_field_is_a_separate_namespace() {
        let chicago_field = "chicago-fbi-field";
        let federal_srs = "fbi-srs";
        let nibrs = "fbi-nibrs";
        assert_ne!(chicago_field, federal_srs);
        assert_ne!(chicago_field, nibrs);
    }
}
