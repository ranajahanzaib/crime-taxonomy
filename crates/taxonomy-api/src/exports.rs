use super::AppState;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{collections::HashMap, sync::Arc};
use tokio::sync::Semaphore;

const ROW_LIMIT: usize = 10_000;
const GRAPH_NODE_LIMIT: usize = 2_000;
const GRAPH_EDGE_LIMIT: usize = 20_000;
static EXPORT_SLOTS: Semaphore = Semaphore::const_new(2);
type ExportError = (StatusCode, Json<Value>);

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExportQuery {
    format: Option<String>,
    system_id: Option<String>,
    release_id: Option<String>,
    q: Option<String>,
    source_system_id: Option<String>,
    target_system_id: Option<String>,
    relationship_type: Option<String>,
    lifecycle: Option<String>,
    evidence_type: Option<String>,
    from_year: Option<i32>,
    to_year: Option<i32>,
}

fn error(status: StatusCode, code: &str) -> ExportError {
    (status, Json(json!({"error": code})))
}

fn database_error(_: sqlx::Error) -> ExportError {
    error(StatusCode::INTERNAL_SERVER_ERROR, "database_query_failed")
}

fn validate(dataset: &str, query: &ExportQuery) -> Result<&'static str, ExportError> {
    let (default, formats, allowed): (&str, &[&str], &[&str]) = match dataset {
        "classifications" => ("csv", &["csv"], &["system_id", "release_id", "q"]),
        "crosswalk" => (
            "json",
            &["csv", "json"],
            &[
                "source_system_id",
                "target_system_id",
                "relationship_type",
                "lifecycle",
            ],
        ),
        "graph" => (
            "json",
            &["json", "graphml", "svg", "png"],
            &["system_id", "release_id"],
        ),
        "observations" => (
            "json",
            &["csv", "json"],
            &[
                "source_system_id",
                "target_system_id",
                "release_id",
                "from_year",
                "to_year",
            ],
        ),
        "evidence" => (
            "json",
            &["csv", "json"],
            &[
                "source_system_id",
                "target_system_id",
                "relationship_type",
                "lifecycle",
                "evidence_type",
            ],
        ),
        _ => return Err(error(StatusCode::NOT_FOUND, "export_dataset_not_found")),
    };
    let format = query.format.as_deref().unwrap_or(default);
    if !formats.contains(&format) {
        return Err(error(StatusCode::BAD_REQUEST, "unsupported_export_format"));
    }
    for (name, present) in [
        ("system_id", query.system_id.is_some()),
        ("release_id", query.release_id.is_some()),
        ("q", query.q.is_some()),
        ("source_system_id", query.source_system_id.is_some()),
        ("target_system_id", query.target_system_id.is_some()),
        ("relationship_type", query.relationship_type.is_some()),
        ("lifecycle", query.lifecycle.is_some()),
        ("evidence_type", query.evidence_type.is_some()),
        ("from_year", query.from_year.is_some()),
        ("to_year", query.to_year.is_some()),
    ] {
        if present && !allowed.contains(&name) {
            return Err(error(StatusCode::BAD_REQUEST, "unsupported_export_filter"));
        }
    }
    if query
        .from_year
        .zip(query.to_year)
        .is_some_and(|(from, to)| from > to)
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid_year_range"));
    }
    if query.relationship_type.as_deref().is_some_and(|v| {
        ![
            "exact_match",
            "close_match",
            "related_match",
            "observed_mapping",
            "possible_mapping",
        ]
        .contains(&v)
    }) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid_relationship_type"));
    }
    if query
        .lifecycle
        .as_deref()
        .is_some_and(|v| !["candidate", "reviewed", "accepted", "rejected"].contains(&v))
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid_lifecycle"));
    }
    if query.evidence_type.as_deref().is_some_and(|v| {
        ![
            "official_definition",
            "official_crosswalk",
            "observed_records",
            "expert_review",
            "conflicting_definition",
        ]
        .contains(&v)
    }) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid_evidence_type"));
    }
    Ok(default)
}

async fn validate_ids(pool: &PgPool, query: &ExportQuery) -> Result<(), ExportError> {
    for id in [
        &query.system_id,
        &query.source_system_id,
        &query.target_system_id,
    ]
    .into_iter()
    .flatten()
    {
        let exists = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM classification_systems WHERE id=$1)",
        )
        .bind(id)
        .fetch_one(pool)
        .await
        .map_err(database_error)?;
        if !exists {
            return Err(error(StatusCode::NOT_FOUND, "system_not_found"));
        }
    }
    if let Some(id) = &query.release_id {
        let system =
            sqlx::query_scalar::<_, String>("SELECT system_id FROM taxonomy_releases WHERE id=$1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(database_error)?
                .ok_or_else(|| error(StatusCode::NOT_FOUND, "release_not_found"))?;
        if query
            .system_id
            .as_ref()
            .is_some_and(|requested| requested != &system)
        {
            return Err(error(StatusCode::BAD_REQUEST, "release_system_mismatch"));
        }
    }
    Ok(())
}

async fn load_items(
    pool: &PgPool,
    dataset: &str,
    q: &ExportQuery,
) -> Result<Vec<Value>, ExportError> {
    let rows = match dataset {
        "classifications" => sqlx::query_scalar::<_, Value>(
            "SELECT jsonb_build_object('id', c.id, 'system_id', c.system_id, 'release_id', v.release_id,
              'code', c.external_code, 'label', v.label, 'description', v.description, 'index_code', v.index_code,
              'active', v.active, 'attributes', v.raw_record)
             FROM classification_concepts c JOIN classification_versions v ON v.concept_id=c.id
             WHERE ($1::text IS NULL OR c.system_id=$1) AND ($2::text IS NULL OR v.release_id=$2)
               AND ($3::text IS NULL OR c.external_code=$3 OR v.label=$3 OR v.search_document @@ websearch_to_tsquery('english',$3) OR v.label % $3)
             ORDER BY c.system_id,c.external_code,c.id,v.release_id LIMIT $4")
            .bind(&q.system_id).bind(&q.release_id).bind(&q.q).bind((ROW_LIMIT + 1) as i64).fetch_all(pool).await,
        "crosswalk" | "evidence" => {
            if dataset == "crosswalk" {
                sqlx::query_scalar::<_, Value>(
                    "SELECT jsonb_build_object('id',m.id,'source_concept_id',s.id,'source_system_id',s.system_id,'source_code',s.external_code,
                      'target_concept_id',t.id,'target_system_id',t.system_id,'target_code',t.external_code,
                      'relationship_type',m.relationship_type,'lifecycle',m.lifecycle,'created_at',m.created_at,
                      'evidence_types',coalesce(e.types,'[]'::jsonb),'evidence_count',coalesce(e.total,0),
                      'source_snapshot_ids',coalesce(e.snapshots,'[]'::jsonb))
                     FROM crosswalk_mappings m JOIN classification_concepts s ON s.id=m.source_concept_id
                     JOIN classification_concepts t ON t.id=m.target_concept_id
                     LEFT JOIN LATERAL (SELECT jsonb_agg(DISTINCT evidence_type ORDER BY evidence_type) AS types,
                       jsonb_agg(DISTINCT source_snapshot_id ORDER BY source_snapshot_id) FILTER (WHERE source_snapshot_id IS NOT NULL) AS snapshots,
                       count(*) AS total FROM mapping_evidence WHERE mapping_id=m.id) e ON true
                     WHERE ($1::text IS NULL OR s.system_id=$1) AND ($2::text IS NULL OR t.system_id=$2)
                       AND ($3::text IS NULL OR m.relationship_type=$3) AND ($4::text IS NULL OR m.lifecycle=$4)
                     ORDER BY m.id LIMIT $5")
                    .bind(&q.source_system_id).bind(&q.target_system_id).bind(&q.relationship_type).bind(&q.lifecycle)
                    .bind((ROW_LIMIT + 1) as i64).fetch_all(pool).await
            } else {
                sqlx::query_scalar::<_, Value>(
                    "SELECT jsonb_build_object('id',e.id,'mapping_id',m.id,'source_concept_id',s.id,'source_system_id',s.system_id,
                      'target_concept_id',t.id,'target_system_id',t.system_id,'relationship_type',m.relationship_type,'lifecycle',m.lifecycle,
                      'evidence_type',e.evidence_type,'observation_count',e.observation_count,'evidence',e.evidence,
                      'source_snapshot_id',e.source_snapshot_id,'retrieved_at',e.retrieved_at)
                     FROM mapping_evidence e JOIN crosswalk_mappings m ON m.id=e.mapping_id
                     JOIN classification_concepts s ON s.id=m.source_concept_id JOIN classification_concepts t ON t.id=m.target_concept_id
                     WHERE ($1::text IS NULL OR s.system_id=$1) AND ($2::text IS NULL OR t.system_id=$2)
                       AND ($3::text IS NULL OR m.relationship_type=$3) AND ($4::text IS NULL OR m.lifecycle=$4)
                       AND ($5::text IS NULL OR e.evidence_type=$5) ORDER BY e.id LIMIT $6")
                    .bind(&q.source_system_id).bind(&q.target_system_id).bind(&q.relationship_type).bind(&q.lifecycle)
                    .bind(&q.evidence_type).bind((ROW_LIMIT + 1) as i64).fetch_all(pool).await
            }
        }
        "observations" => sqlx::query_scalar::<_, Value>(
            "SELECT jsonb_build_object('source_concept_id',s.id,'source_system_id',s.system_id,'source_code',s.external_code,
              'target_concept_id',t.id,'target_system_id',t.system_id,'target_code',t.external_code,'year',o.year,
              'record_count',o.record_count,'source_snapshot_id',o.source_snapshot_id)
             FROM classification_observations o JOIN classification_concepts s ON s.id=o.iucr_concept_id
             JOIN classification_concepts t ON t.id=o.chicago_fbi_concept_id JOIN source_snapshots ss ON ss.id=o.source_snapshot_id
             WHERE ($1::text IS NULL OR s.system_id=$1) AND ($2::text IS NULL OR t.system_id=$2)
               AND ($3::text IS NULL OR ss.release_id=$3) AND ($4::int IS NULL OR o.year >= $4) AND ($5::int IS NULL OR o.year <= $5)
             ORDER BY s.id,t.id,o.year,o.source_snapshot_id LIMIT $6")
            .bind(&q.source_system_id).bind(&q.target_system_id).bind(&q.release_id).bind(q.from_year).bind(q.to_year)
            .bind((ROW_LIMIT + 1) as i64).fetch_all(pool).await,
        "graph" => sqlx::query_scalar::<_, Value>(
            "SELECT data FROM (SELECT DISTINCT ON (c.id) c.id, jsonb_build_object('id',c.id,'system_id',c.system_id,
              'release_id',v.release_id,'code',c.external_code,'label',v.label,'description',v.description,'active',v.active) AS data
             FROM classification_concepts c JOIN classification_versions v ON v.concept_id=c.id JOIN taxonomy_releases r ON r.id=v.release_id
             WHERE ($1::text IS NULL OR c.system_id=$1) AND ($2::text IS NULL OR v.release_id=$2)
             ORDER BY c.id,r.retrieved_at DESC,r.id DESC) nodes ORDER BY id LIMIT $3")
            .bind(&q.system_id).bind(&q.release_id).bind((GRAPH_NODE_LIMIT + 1) as i64).fetch_all(pool).await,
        _ => unreachable!(),
    }.map_err(database_error)?;
    let limit = if dataset == "graph" {
        GRAPH_NODE_LIMIT
    } else {
        ROW_LIMIT
    };
    if rows.len() > limit {
        return Err(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "export_limit_exceeded",
        ));
    }
    Ok(rows)
}

async fn load_edges(pool: &PgPool, nodes: &[Value]) -> Result<Vec<Value>, ExportError> {
    let selected: Vec<(String, String)> = nodes
        .iter()
        .filter_map(|n| {
            Some((
                n["id"].as_str()?.to_owned(),
                n["release_id"].as_str()?.to_owned(),
            ))
        })
        .collect();
    let (ids, releases): (Vec<_>, Vec<_>) = selected.into_iter().unzip();
    let rows = sqlx::query_scalar::<_, Value>(
        "WITH selected AS (SELECT * FROM unnest($1::text[], $2::text[]) AS n(id, release_id))
         SELECT data FROM (
           SELECT jsonb_build_object('source_id',r.source_concept_id,'target_id',r.target_concept_id,'relationship_type',r.relationship_type,
             'kind',CASE WHEN r.relationship_type IN ('supersedes','replaced_by') THEN 'temporal' ELSE 'hierarchy' END,
             'release_id',r.release_id,'source_snapshot_id',r.source_snapshot_id,'lifecycle',NULL) AS data FROM classification_relationships r
           JOIN selected s ON s.id=r.source_concept_id AND s.release_id=r.release_id
           JOIN selected t ON t.id=r.target_concept_id AND t.release_id=r.release_id
           UNION ALL
           SELECT jsonb_build_object('source_id',m.source_concept_id,'target_id',m.target_concept_id,'relationship_type',m.relationship_type,
             'kind','mapping','release_id',NULL,'lifecycle',m.lifecycle,'mapping_id',m.id,
             'evidence_types',coalesce((SELECT jsonb_agg(DISTINCT evidence_type ORDER BY evidence_type) FROM mapping_evidence WHERE mapping_id=m.id),'[]'::jsonb),
             'source_snapshot_ids',coalesce((SELECT jsonb_agg(DISTINCT source_snapshot_id ORDER BY source_snapshot_id) FROM mapping_evidence WHERE mapping_id=m.id AND source_snapshot_id IS NOT NULL),'[]'::jsonb))
           FROM crosswalk_mappings m JOIN selected s ON s.id=m.source_concept_id JOIN selected t ON t.id=m.target_concept_id
         ) edges ORDER BY data->>'source_id',data->>'target_id',data->>'kind',data->>'relationship_type',data->>'release_id' LIMIT $3")
        .bind(&ids).bind(&releases).bind((GRAPH_EDGE_LIMIT + 1) as i64).fetch_all(pool).await.map_err(database_error)?;
    if rows.len() > GRAPH_EDGE_LIMIT {
        return Err(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "export_limit_exceeded",
        ));
    }
    Ok(rows)
}

async fn manifest(
    pool: &PgPool,
    dataset: &str,
    q: &ExportQuery,
    items: &[Value],
    edges: &[Value],
) -> Result<Value, ExportError> {
    let releases = sqlx::query_scalar::<_, Value>(
        "SELECT to_jsonb(r) FROM taxonomy_releases r WHERE ($1::text IS NULL OR r.id=$1)
          AND ($2::text IS NULL OR r.system_id=$2)
          AND (($3::text IS NULL AND $4::text IS NULL) OR r.system_id=$3 OR r.system_id=$4)
         ORDER BY r.system_id,r.retrieved_at,r.id LIMIT $5",
    )
    .bind(&q.release_id)
    .bind(&q.system_id)
    .bind(&q.source_system_id)
    .bind(&q.target_system_id)
    .bind((ROW_LIMIT + 1) as i64)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    if releases.len() > ROW_LIMIT {
        return Err(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "export_limit_exceeded",
        ));
    }
    let release_ids: Vec<&str> = releases.iter().filter_map(|r| r["id"].as_str()).collect();
    let mut snapshot_ids: Vec<i64> = items
        .iter()
        .chain(edges)
        .filter_map(|item| item["source_snapshot_id"].as_i64())
        .collect();
    for item in items.iter().chain(edges) {
        if let Some(ids) = item["source_snapshot_ids"].as_array() {
            snapshot_ids.extend(ids.iter().filter_map(Value::as_i64));
        }
    }
    snapshot_ids.sort_unstable();
    snapshot_ids.dedup();
    let snapshots = sqlx::query_scalar::<_, Value>(
        "SELECT jsonb_build_object('id',s.id,'source_id',s.source_id,'source_title',src.title,'source_url',s.source_url,
          'sha256',s.sha256,'byte_count',s.byte_count,'retrieved_at',s.retrieved_at,'release',to_jsonb(r))
         FROM source_snapshots s JOIN sources src ON src.id=s.source_id JOIN taxonomy_releases r ON r.id=s.release_id
         WHERE s.release_id=ANY($1) OR s.id=ANY($2) ORDER BY s.id LIMIT $3")
        .bind(&release_ids).bind(&snapshot_ids).bind((ROW_LIMIT + 1) as i64).fetch_all(pool).await.map_err(database_error)?;
    if snapshots.len() > ROW_LIMIT {
        return Err(error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "export_limit_exceeded",
        ));
    }
    Ok(
        json!({"dataset": dataset, "filters": q, "releases": releases, "source_snapshots": snapshots,
        "relationship_semantics": "Hierarchy, temporal relationships, and crosswalk mappings retain their stored types and directions. Observed associations do not establish equivalence.",
        "evidence_strength": "Stored lifecycle and evidence types are reported where applicable. No confidence score is inferred.",
        "visual_layout": (dataset == "graph").then_some("SVG and PNG use a deterministic circular layout ordered by classification ID.")}),
    )
}

fn xml(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            '\t' | '\n' | '\r' => c,
            c if c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}' => c,
            _ => '\u{fffd}',
        })
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn scalar(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn csv_bytes(dataset: &str, items: &[Value], manifest: &Value) -> Result<Vec<u8>, ExportError> {
    let columns: &[&str] = match dataset {
        "classifications" => &[
            "id",
            "system_id",
            "release_id",
            "code",
            "label",
            "description",
            "index_code",
            "active",
            "attributes",
        ],
        "crosswalk" => &[
            "id",
            "source_concept_id",
            "source_system_id",
            "source_code",
            "target_concept_id",
            "target_system_id",
            "target_code",
            "relationship_type",
            "lifecycle",
            "created_at",
            "evidence_types",
            "evidence_count",
            "source_snapshot_ids",
        ],
        "observations" => &[
            "source_concept_id",
            "source_system_id",
            "source_code",
            "target_concept_id",
            "target_system_id",
            "target_code",
            "year",
            "record_count",
            "source_snapshot_id",
        ],
        "evidence" => &[
            "id",
            "mapping_id",
            "source_concept_id",
            "source_system_id",
            "target_concept_id",
            "target_system_id",
            "relationship_type",
            "lifecycle",
            "evidence_type",
            "observation_count",
            "evidence",
            "source_snapshot_id",
            "retrieved_at",
        ],
        _ => return Err(error(StatusCode::BAD_REQUEST, "unsupported_export_format")),
    };
    let failed = || error(StatusCode::INTERNAL_SERVER_ERROR, "export_encoding_failed");
    let mut writer = csv::Writer::from_writer(Vec::new());
    let mut header = vec!["record_type", "manifest"];
    header.extend_from_slice(columns);
    writer.write_record(header).map_err(|_| failed())?;
    let mut metadata = vec!["".to_owned(); columns.len() + 2];
    metadata[0] = "manifest".to_owned();
    metadata[1] = manifest.to_string();
    writer.write_record(metadata).map_err(|_| failed())?;
    for item in items {
        let mut record = vec!["data".to_owned(), String::new()];
        record.extend(columns.iter().map(|key| scalar(&item[*key])));
        writer.write_record(record).map_err(|_| failed())?;
    }
    writer.into_inner().map_err(|_| failed())
}

fn graph_positions(nodes: &[Value]) -> HashMap<String, (f64, f64)> {
    let count = nodes.len().max(1) as f64;
    nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            let angle = std::f64::consts::TAU * index as f64 / count;
            Some((
                node["id"].as_str()?.to_owned(),
                (500.0 + 440.0 * angle.cos(), 500.0 + 440.0 * angle.sin()),
            ))
        })
        .collect()
}

fn graphml(nodes: &[Value], edges: &[Value], manifest: &Value) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><graphml xmlns=\"http://graphml.graphdrawing.org/xmlns\"><key id=\"manifest\" for=\"graph\" attr.name=\"manifest\" attr.type=\"string\"/><key id=\"node_data\" for=\"node\" attr.name=\"data\" attr.type=\"string\"/><key id=\"edge_data\" for=\"edge\" attr.name=\"data\" attr.type=\"string\"/><graph id=\"taxonomy\" edgedefault=\"directed\">",
    );
    out.push_str(&format!(
        "<data key=\"manifest\">{}</data>",
        xml(&manifest.to_string())
    ));
    let mut ids = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        if let Some(id) = node["id"].as_str() {
            ids.insert(id, index);
        }
        out.push_str(&format!(
            "<node id=\"n{index}\"><data key=\"node_data\">{}</data></node>",
            xml(&node.to_string())
        ));
    }
    for (index, edge) in edges.iter().enumerate() {
        if let (Some(source), Some(target)) = (
            edge["source_id"].as_str().and_then(|id| ids.get(id)),
            edge["target_id"].as_str().and_then(|id| ids.get(id)),
        ) {
            out.push_str(&format!("<edge id=\"e{index}\" source=\"n{source}\" target=\"n{target}\"><data key=\"edge_data\">{}</data></edge>", xml(&edge.to_string())));
        }
    }
    out.push_str("</graph></graphml>");
    out
}

fn svg(nodes: &[Value], edges: &[Value], manifest: &Value) -> String {
    let positions = graph_positions(nodes);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"2400\" height=\"2400\" viewBox=\"0 0 1000 1000\"><metadata>{}</metadata><rect width=\"1000\" height=\"1000\" fill=\"#101a2b\"/>",
        xml(&manifest.to_string())
    );
    for edge in edges {
        if let (Some(&(x1, y1)), Some(&(x2, y2))) = (
            edge["source_id"].as_str().and_then(|id| positions.get(id)),
            edge["target_id"].as_str().and_then(|id| positions.get(id)),
        ) {
            let color = if edge["kind"] == "mapping" {
                "#c99b59"
            } else {
                "#587da1"
            };
            out.push_str(&format!("<line x1=\"{x1:.2}\" y1=\"{y1:.2}\" x2=\"{x2:.2}\" y2=\"{y2:.2}\" stroke=\"{color}\" stroke-width=\"0.7\"/>"));
        }
    }
    for node in nodes {
        if let Some(&(x, y)) = node["id"].as_str().and_then(|id| positions.get(id)) {
            out.push_str(&format!("<circle cx=\"{x:.2}\" cy=\"{y:.2}\" r=\"3\" fill=\"#8ecce3\"><title>{}</title></circle>", xml(&scalar(&node["label"]))));
            if nodes.len() <= 100 {
                out.push_str(&format!(
                    "<text x=\"{x:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"monospace\" font-size=\"5\" fill=\"#ffffff\">{}</text>",
                    y + 8.0, xml(&scalar(&node["code"]))
                ));
            }
        }
    }
    out.push_str("</svg>");
    out
}

fn glyph(character: char) -> [u8; 7] {
    match character.to_ascii_uppercase() {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 18, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 31],
        '/' => [1, 1, 2, 4, 8, 16, 16],
        _ => [0; 7],
    }
}

fn png_bytes(nodes: &[Value], edges: &[Value], manifest: &Value) -> Result<Vec<u8>, ExportError> {
    const SIZE: i32 = 2400;
    let failed = || error(StatusCode::INTERNAL_SERVER_ERROR, "export_encoding_failed");
    let mut pixels = vec![0u8; (SIZE * SIZE * 3) as usize];
    for pixel in pixels.as_chunks_mut::<3>().0 {
        *pixel = [16, 26, 43];
    }
    let positions: HashMap<_, _> = graph_positions(nodes)
        .into_iter()
        .map(|(id, (x, y))| {
            (
                id,
                (
                    (x * f64::from(SIZE) / 1000.0) as i32,
                    (y * f64::from(SIZE) / 1000.0) as i32,
                ),
            )
        })
        .collect();
    let mut put = |x: i32, y: i32, color: [u8; 3]| {
        if (0..SIZE).contains(&x) && (0..SIZE).contains(&y) {
            let index = ((y * SIZE + x) * 3) as usize;
            pixels[index..index + 3].copy_from_slice(&color);
        }
    };
    for edge in edges {
        if let (Some(&(mut x, mut y)), Some(&(end_x, end_y))) = (
            edge["source_id"].as_str().and_then(|id| positions.get(id)),
            edge["target_id"].as_str().and_then(|id| positions.get(id)),
        ) {
            let color = if edge["kind"] == "mapping" {
                [201, 155, 89]
            } else {
                [88, 125, 161]
            };
            let dx = (end_x - x).abs();
            let sx = if x < end_x { 1 } else { -1 };
            let dy = -(end_y - y).abs();
            let sy = if y < end_y { 1 } else { -1 };
            let mut err = dx + dy;
            loop {
                put(x, y, color);
                if x == end_x && y == end_y {
                    break;
                }
                let twice = 2 * err;
                if twice >= dy {
                    err += dy;
                    x += sx;
                }
                if twice <= dx {
                    err += dx;
                    y += sy;
                }
            }
        }
    }
    for &(x, y) in positions.values() {
        for dx in -7..=7 {
            for dy in -7..=7 {
                if dx * dx + dy * dy <= 49 {
                    put(x + dx, y + dy, [142, 204, 227]);
                }
            }
        }
    }
    if nodes.len() <= 100 {
        for node in nodes {
            if let Some(&(x, y)) = node["id"].as_str().and_then(|id| positions.get(id)) {
                let code: Vec<_> = node["code"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(16)
                    .collect();
                let left = x - code.len() as i32 * 12 / 2;
                for (index, character) in code.into_iter().enumerate() {
                    for (row, bits) in glyph(character).into_iter().enumerate() {
                        for column in 0..5 {
                            if bits & (1 << (4 - column)) != 0 {
                                for dx in 0..2 {
                                    for dy in 0..2 {
                                        put(
                                            left + index as i32 * 12 + column * 2 + dx,
                                            y + 12 + row as i32 * 2 + dy,
                                            [240, 245, 250],
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let mut output = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut output, SIZE as u32, SIZE as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        // PNG text chunks use Latin-1. Escape non-ASCII characters in the JSON manifest.
        let ascii_json = |value: String| {
            value
                .chars()
                .flat_map(|c| {
                    if c.is_ascii() {
                        c.to_string()
                    } else {
                        let mut units = [0u16; 2];
                        c.encode_utf16(&mut units)
                            .iter()
                            .map(|u| format!("\\u{u:04x}"))
                            .collect::<String>()
                    }
                    .chars()
                    .collect::<Vec<_>>()
                })
                .collect::<String>()
        };
        encoder
            .add_text_chunk("Manifest".to_owned(), ascii_json(manifest.to_string()))
            .map_err(|_| failed())?;
        encoder
            .add_text_chunk(
                "Graph".to_owned(),
                ascii_json(json!({"nodes": nodes, "edges": edges}).to_string()),
            )
            .map_err(|_| failed())?;
        let mut writer = encoder.write_header().map_err(|_| failed())?;
        writer.write_image_data(&pixels).map_err(|_| failed())?;
    }
    Ok(output)
}

fn encode(
    dataset: &str,
    format: &str,
    items: Vec<Value>,
    edges: Vec<Value>,
    manifest: Value,
) -> Result<Vec<u8>, ExportError> {
    match format {
        "csv" => csv_bytes(dataset, &items, &manifest),
        "json" => {
            let data = if dataset == "graph" {
                json!({"nodes": items, "edges": edges})
            } else {
                json!({"items": items})
            };
            serde_json::to_vec(&json!({"manifest": manifest, "data": data}))
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "export_encoding_failed"))
        }
        "graphml" => Ok(graphml(&items, &edges, &manifest).into_bytes()),
        "svg" => Ok(svg(&items, &edges, &manifest).into_bytes()),
        "png" => png_bytes(&items, &edges, &manifest),
        _ => Err(error(StatusCode::BAD_REQUEST, "unsupported_export_format")),
    }
}

pub(super) async fn export(
    State(state): State<Arc<AppState>>,
    Path(dataset): Path<String>,
    Query(query): Query<ExportQuery>,
) -> Response {
    async fn run(
        state: Arc<AppState>,
        dataset: String,
        query: ExportQuery,
    ) -> Result<Response, ExportError> {
        let default = validate(&dataset, &query)?;
        let format = query.format.as_deref().unwrap_or(default).to_owned();
        let pool = state
            .database
            .as_ref()
            .ok_or_else(|| error(StatusCode::SERVICE_UNAVAILABLE, "database_unavailable"))?;
        let permit = EXPORT_SLOTS
            .try_acquire()
            .map_err(|_| error(StatusCode::TOO_MANY_REQUESTS, "export_capacity_exceeded"))?;
        validate_ids(pool, &query).await?;
        let items = load_items(pool, &dataset, &query).await?;
        let edges = if dataset == "graph" {
            load_edges(pool, &items).await?
        } else {
            Vec::new()
        };
        let manifest = manifest(pool, &dataset, &query, &items, &edges).await?;
        let filename = format!("crime-taxonomy-{dataset}.{format}");
        let content_type = match format.as_str() {
            "csv" => "text/csv; charset=utf-8",
            "json" => "application/json",
            "graphml" => "application/graphml+xml",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            _ => unreachable!(),
        };
        let bytes = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            encode(&dataset, &format, items, edges, manifest)
        })
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "export_encoding_failed"))??;
        Ok((
            [
                (header::CONTENT_TYPE, content_type.to_owned()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{filename}\""),
                ),
                (header::CACHE_CONTROL, "no-store".to_owned()),
            ],
            bytes,
        )
            .into_response())
    }
    match run(state, dataset, query).await {
        Ok(response) => response,
        Err(error) => error.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use std::{env, io::Cursor};

    #[test]
    fn formats_and_filters_are_validated() {
        let mut query = ExportQuery::default();
        assert_eq!(validate("classifications", &query).unwrap(), "csv");
        query.format = Some("png".into());
        assert_eq!(
            validate("crosswalk", &query).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        query.format = None;
        query.from_year = Some(2020);
        assert_eq!(
            validate("graph", &query).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        query.to_year = Some(2019);
        assert_eq!(
            validate("observations", &query).unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            validate("missing", &query).unwrap_err().0,
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn encoders_preserve_metadata_and_escape_data() {
        let nodes = vec![
            json!({"id":"a","label":"A & <B>"}),
            json!({"id":"b","label":"Second"}),
        ];
        let edges = vec![json!({"source_id":"a","target_id":"b","kind":"mapping"})];
        let metadata = json!({"dataset":"graph","note":"café & data"});
        let ml = graphml(&nodes, &edges, &metadata);
        assert!(ml.contains("graphml.graphdrawing.org"));
        assert!(ml.contains("&amp;"));
        assert!(ml.contains("source=\"n0\" target=\"n1\""));
        let image = svg(&nodes, &edges, &metadata);
        assert!(image.contains("A &amp; &lt;B&gt;"));
        let bytes = png_bytes(&nodes, &edges, &metadata).unwrap();
        let reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (2400, 2400));
        let csv = csv_bytes(
            "classifications",
            &[json!({"id":"a","label":"A, \"B\"","code":"001"})],
            &metadata,
        )
        .unwrap();
        let mut reader = csv::Reader::from_reader(csv.as_slice());
        let records: Vec<_> = reader.records().map(Result::unwrap).collect();
        assert_eq!(&records[0][0], "manifest");
        assert_eq!(&records[1][0], "data");
        assert!(records[1].iter().any(|value| value == "A, \"B\""));
        assert!(records[1].iter().any(|value| value == "001"));
    }

    #[tokio::test]
    async fn export_reports_unconfigured_database() {
        let response = export(
            State(Arc::new(AppState { database: None })),
            Path("graph".into()),
            Query(ExportQuery::default()),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    #[ignore = "requires the migrated PostgreSQL service"]
    async fn exports_use_filtered_persisted_data_and_provenance() {
        let pool = PgPool::connect(&env::var("DATABASE_URL").expect("DATABASE_URL must be set"))
            .await
            .unwrap();
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let release = format!("api-export-release-{unique}");
        let target_release = format!("api-export-target-release-{unique}");
        let source = format!("api-export-source-{unique}");
        let target = format!("api-export-target-{unique}");
        let child = format!("api-export-child-{unique}");
        let registry = format!("api-export-registry-{unique}");
        for (id, system) in [
            (&release, "chicago-iucr"),
            (&target_release, "chicago-fbi-field"),
        ] {
            sqlx::query("INSERT INTO taxonomy_releases (id,system_id,label,source_url,retrieved_at) VALUES ($1,$2,$1,'https://example.invalid/release',now())")
                .bind(id).bind(system).execute(&pool).await.unwrap();
        }
        for (id, system, version) in [
            (&source, "chicago-iucr", &release),
            (&child, "chicago-iucr", &release),
            (&target, "chicago-fbi-field", &target_release),
        ] {
            sqlx::query("INSERT INTO classification_concepts (id,system_id,external_code) VALUES ($1,$2,$1)")
                .bind(id).bind(system).execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO classification_versions (concept_id,release_id,label,raw_record) VALUES ($1,$2,$1,'{}')")
                .bind(id).bind(version).execute(&pool).await.unwrap();
        }
        sqlx::query("INSERT INTO classification_relationships (release_id,source_concept_id,target_concept_id,relationship_type) VALUES ($1,$2,$3,'belongs_to')")
            .bind(&release).bind(&child).bind(&source).execute(&pool).await.unwrap();
        let mapping: i64 = sqlx::query_scalar("INSERT INTO crosswalk_mappings (source_concept_id,target_concept_id,relationship_type,lifecycle) VALUES ($1,$2,'observed_mapping','candidate') RETURNING id")
            .bind(&source).bind(&target).fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO sources (id,title,publisher,source_url,authority_level) VALUES ($1,$1,'Test','https://example.invalid/source','official')")
            .bind(&registry).execute(&pool).await.unwrap();
        let snapshot: i64 = sqlx::query_scalar("INSERT INTO source_snapshots (source_id,release_id,source_url,file_path,sha256,byte_count,retrieved_at) VALUES ($1,$2,'https://example.invalid/snapshot','test.json',repeat('a',64),1,now()) RETURNING id")
            .bind(&registry).bind(&release).fetch_one(&pool).await.unwrap();
        sqlx::query(
            "UPDATE classification_relationships SET source_snapshot_id=$1 WHERE release_id=$2",
        )
        .bind(snapshot)
        .bind(&release)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO mapping_evidence (mapping_id,evidence_type,source_snapshot_id,observation_count,retrieved_at) VALUES ($1,'observed_records',$2,7,now())")
            .bind(mapping).bind(snapshot).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO classification_observations (iucr_concept_id,chicago_fbi_concept_id,year,record_count,source_snapshot_id) VALUES ($1,$2,2020,7,$3)")
            .bind(&source).bind(&target).bind(snapshot).execute(&pool).await.unwrap();
        let state = State(Arc::new(AppState {
            database: Some(pool.clone()),
        }));
        let pair = ExportQuery {
            source_system_id: Some("chicago-iucr".into()),
            target_system_id: Some("chicago-fbi-field".into()),
            ..Default::default()
        };
        let response = export(state.clone(), Path("crosswalk".into()), Query(pair.clone())).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 10_000_000).await.unwrap();
        let data: Value = serde_json::from_slice(&body).unwrap();
        assert!(
            data["data"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == mapping && item["evidence_count"] == 1)
        );
        assert!(
            data["manifest"]["source_snapshots"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == snapshot)
        );
        let response = export(
            state.clone(),
            Path("observations".into()),
            Query(ExportQuery {
                release_id: Some(release.clone()),
                from_year: Some(2020),
                to_year: Some(2020),
                ..pair.clone()
            }),
        )
        .await;
        let body = to_bytes(response.into_body(), 10_000_000).await.unwrap();
        let data: Value = serde_json::from_slice(&body).unwrap();
        assert!(
            data["data"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["source_snapshot_id"] == snapshot && item["record_count"] == 7)
        );
        let response = export(
            state.clone(),
            Path("evidence".into()),
            Query(ExportQuery {
                evidence_type: Some("observed_records".into()),
                ..pair.clone()
            }),
        )
        .await;
        let body = to_bytes(response.into_body(), 10_000_000).await.unwrap();
        let data: Value = serde_json::from_slice(&body).unwrap();
        assert!(
            data["data"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["mapping_id"] == mapping && item["observation_count"] == 7)
        );
        let response = export(
            state.clone(),
            Path("graph".into()),
            Query(ExportQuery {
                release_id: Some(release.clone()),
                ..Default::default()
            }),
        )
        .await;
        let body = to_bytes(response.into_body(), 10_000_000).await.unwrap();
        let data: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(data["data"]["nodes"].as_array().unwrap().len(), 2);
        assert_eq!(data["data"]["edges"][0]["relationship_type"], "belongs_to");
        assert_eq!(data["data"]["edges"][0]["source_snapshot_id"], snapshot);
        let response = export(
            state.clone(),
            Path("classifications".into()),
            Query(ExportQuery {
                release_id: Some(release.clone()),
                ..Default::default()
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 10_000_000).await.unwrap();
        let mut csv = csv::Reader::from_reader(body.as_ref());
        assert_eq!(csv.records().count(), 3);
        let response = export(
            state,
            Path("graph".into()),
            Query(ExportQuery {
                release_id: Some("missing-release".into()),
                ..Default::default()
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        sqlx::query("DELETE FROM classification_observations WHERE source_snapshot_id=$1")
            .bind(snapshot)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM crosswalk_mappings WHERE id=$1")
            .bind(mapping)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_relationships WHERE release_id=$1")
            .bind(&release)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_versions WHERE release_id IN ($1,$2)")
            .bind(&release)
            .bind(&target_release)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM classification_concepts WHERE id IN ($1,$2,$3)")
            .bind(&source)
            .bind(&child)
            .bind(&target)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM source_snapshots WHERE id=$1")
            .bind(snapshot)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM sources WHERE id=$1")
            .bind(&registry)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM taxonomy_releases WHERE id IN ($1,$2)")
            .bind(&release)
            .bind(&target_release)
            .execute(&pool)
            .await
            .unwrap();
    }
}
