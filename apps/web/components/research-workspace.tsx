"use client";

import CityDisclaimer from "@/components/city-disclaimer";
import { ArrowLeft, Download, Search } from "lucide-react";
import Link from "next/link";
import { useEffect, useMemo, useState, useSyncExternalStore } from "react";

type IUCR = {
  iucr: string;
  primary_description: string;
  secondary_description: string;
  index_code: string;
  active: boolean;
};
type Observation = {
  iucr: string;
  fbi_code: string;
  year: number;
  records: number;
};
type SourceManifest = {
  retrieved_at?: string;
  sources?: {
    chicago_iucr_catalog?: {
      dataset_id?: string;
      title?: string;
      catalog_snapshot?: {
        file?: string;
        sha256?: string;
        source_url?: string;
      };
    };
    chicago_crime_observations?: {
      dataset_id?: string;
      aggregation?: string;
      source_snapshot?: {
        file?: string;
        sha256?: string;
        source_url?: string;
      };
    };
  };
};
type Props = { path: string[] };
const plural = new Intl.NumberFormat("en-US");
const subscribeToLocation = (callback: () => void) => {
  window.addEventListener("popstate", callback);
  return () => window.removeEventListener("popstate", callback);
};
const getLocationSearch = () => window.location.search;
const getServerLocationSearch = () => "";

export default function ResearchWorkspace({ path }: Props) {
  const route = path[0] ?? "";
  const codeParam = path[0] === "classification" ? path[1] : undefined;
  const [catalog, setCatalog] = useState<IUCR[]>([]);
  const [observations, setObservations] = useState<Observation[]>([]);
  const [manifest, setManifest] = useState<SourceManifest | null>(null);
  const [q, setQ] = useState("");
  const locationSearch = useSyncExternalStore(
    subscribeToLocation,
    getLocationSearch,
    getServerLocationSearch,
  );
  const query = new URLSearchParams(locationSearch);
  const left = query.get("left") ?? "0110";
  const right = query.get("right") ?? "0130";

  const updateComparison = (key: "left" | "right", value: string) => {
    const params = new URLSearchParams(window.location.search);
    params.set(key, value);
    history.replaceState(null, "", `/compare/?${params}`);
    window.dispatchEvent(new PopStateEvent("popstate"));
  };

  useEffect(() => {
    Promise.all([
      fetch("/data/iucr.json").then((r) => r.json()),
      fetch("/data/observations.json").then((r) => r.json()),
      fetch("/data/manifest.json").then((r) => r.json()),
    ])
      .then(
        ([codes, obs, sourceManifest]: [
          IUCR[],
          Observation[],
          SourceManifest,
        ]) => {
          setCatalog(codes);
          setObservations(obs);
          setManifest(sourceManifest);
        },
      )
      .catch(() => {});
  }, []);

  const title =
    route === "explore"
      ? "Taxonomy browser"
      : route === "crosswalk"
        ? path[1] === "matrix"
          ? "Observed association matrix"
          : "Crosswalk laboratory"
        : route === "ambiguities"
          ? "Divergent observations"
          : route === "compare"
            ? "Classification comparison"
            : route === "evidence"
              ? "Evidence explorer"
              : route === "changes"
                ? "Taxonomy evolution"
                : route === "sources"
                  ? "Source registry"
                  : route === "methodology"
                    ? "Research methodology"
                    : codeParam
                      ? `IUCR ${codeParam}`
                      : "Research workspace";
  const catalogByCode = useMemo(
    () => new Map(catalog.map((d) => [d.iucr, d])),
    [catalog],
  );
  const pairCounts = useMemo(() => {
    const pairs = new Map<string, number>();
    observations.forEach((o) =>
      pairs.set(
        `${o.iucr}|${o.fbi_code}`,
        (pairs.get(`${o.iucr}|${o.fbi_code}`) ?? 0) + o.records,
      ),
    );
    return pairs;
  }, [observations]);
  const filteredCatalog = catalog.filter((d) =>
    `${d.iucr} ${d.primary_description} ${d.secondary_description}`
      .toLowerCase()
      .includes(q.toLowerCase()),
  );
  const exportCatalogCsv = () => {
    const source = manifest?.sources?.chicago_iucr_catalog;
    const columns = [
      "iucr",
      "primary_description",
      "secondary_description",
      "index_code",
      "active",
      "source_dataset_id",
      "source_title",
      "source_snapshot_file",
      "source_sha256",
      "source_url",
      "filter_query",
      "row_count",
      "retrieved_at",
    ];
    const rows = filteredCatalog.map((entry) => [
      entry.iucr,
      entry.primary_description,
      entry.secondary_description,
      entry.index_code,
      entry.active,
      source?.dataset_id,
      source?.title,
      source?.catalog_snapshot?.file,
      source?.catalog_snapshot?.sha256,
      source?.catalog_snapshot?.source_url,
      q.trim() || null,
      filteredCatalog.length,
      manifest?.retrieved_at,
    ]);
    const csvCell = (value: unknown) =>
      `"${String(value ?? "").replace(/"/g, '""')}"`;
    const csv = [columns, ...rows]
      .map((row) => row.map(csvCell).join(","))
      .join("\r\n");
    const url = URL.createObjectURL(
      new Blob([csv], { type: "text/csv;charset=utf-8" }),
    );
    const anchor = document.createElement("a");
    const retrievedDate =
      manifest?.retrieved_at?.slice(0, 10).replace(/-/g, "") ?? "snapshot";
    anchor.href = url;
    anchor.download = `chicago-iucr-catalog-${retrievedDate}-filtered.csv`;
    anchor.click();
    URL.revokeObjectURL(url);
  };
  const pairs = [...pairCounts]
    .map(([key, count]) => {
      const [iucr, fbi] = key.split("|");
      return { iucr, fbi, count, code: catalogByCode.get(iucr) };
    })
    .filter((d) =>
      `${d.iucr} ${d.fbi} ${d.code?.primary_description ?? ""} ${d.code?.secondary_description ?? ""}`
        .toLowerCase()
        .includes(q.toLowerCase()),
    )
    .sort((a, b) => b.count - a.count);
  const evidenceRows = observations
    .filter((observation) =>
      `${observation.iucr} ${observation.fbi_code} ${observation.year} ${catalogByCode.get(observation.iucr)?.secondary_description ?? ""}`
        .toLowerCase()
        .includes(q.toLowerCase()),
    )
    .slice(0, 2500);
  const code = catalogByCode.get(codeParam ?? "");
  const associated = observations.filter((o) => o.iucr === codeParam);
  const recordsFor = (candidate: string) =>
    observations
      .filter((o) => o.iucr === candidate)
      .reduce((sum, o) => sum + o.records, 0);
  const exportCsv = (
    rows: { iucr: string; fbi: string; count: number }[],
    name: string,
  ) => {
    const catalogSource = manifest?.sources?.chicago_iucr_catalog;
    const observationsSource = manifest?.sources?.chicago_crime_observations;
    const columns = [
      "iucr",
      "primary_description",
      "secondary_description",
      "chicago_published_fbi_code",
      "observed_records",
      "relationship_type",
      "evidence_type",
      "relationship_semantics",
      "catalog_dataset_id",
      "catalog_snapshot_file",
      "catalog_sha256",
      "catalog_source_url",
      "observations_dataset_id",
      "observations_aggregation",
      "observations_snapshot_file",
      "observations_sha256",
      "observations_source_url",
      "filter_query",
      "retrieved_at",
    ];
    const csvCell = (value: unknown) =>
      `"${String(value ?? "").replace(/"/g, '""')}"`;
    const csv = [
      columns,
      ...rows.map((row) => {
        const classification = catalogByCode.get(row.iucr);
        return [
          row.iucr,
          classification?.primary_description,
          classification?.secondary_description,
          row.fbi,
          row.count,
          "observed_association",
          "observed_records",
          "Chicago record co-occurrence; this does not establish semantic equivalence.",
          catalogSource?.dataset_id,
          catalogSource?.catalog_snapshot?.file,
          catalogSource?.catalog_snapshot?.sha256,
          catalogSource?.catalog_snapshot?.source_url,
          observationsSource?.dataset_id,
          observationsSource?.aggregation,
          observationsSource?.source_snapshot?.file,
          observationsSource?.source_snapshot?.sha256,
          observationsSource?.source_snapshot?.source_url,
          q.trim() || null,
          manifest?.retrieved_at,
        ];
      }),
    ]
      .map((row) => row.map(csvCell).join(","))
      .join("\r\n");
    const url = URL.createObjectURL(
      new Blob([csv], { type: "text/csv;charset=utf-8" }),
    );
    const a = document.createElement("a");
    a.href = url;
    a.download = name;
    a.click();
    URL.revokeObjectURL(url);
  };
  const exportCrosswalkJson = () => {
    const catalogSource = manifest?.sources?.chicago_iucr_catalog;
    const observationsSource = manifest?.sources?.chicago_crime_observations;
    const payload = {
      export_type: "observed_crosswalk",
      schema_version: 1,
      generated_at: new Date().toISOString(),
      filters: { query: q.trim() || null },
      retrieval_date: manifest?.retrieved_at ?? null,
      provenance: {
        catalog: {
          dataset_id: catalogSource?.dataset_id ?? null,
          title: catalogSource?.title ?? null,
          snapshot_file: catalogSource?.catalog_snapshot?.file ?? null,
          sha256: catalogSource?.catalog_snapshot?.sha256 ?? null,
          source_url: catalogSource?.catalog_snapshot?.source_url ?? null,
        },
        observations: {
          dataset_id: observationsSource?.dataset_id ?? null,
          aggregation: observationsSource?.aggregation ?? null,
          snapshot_file: observationsSource?.source_snapshot?.file ?? null,
          sha256: observationsSource?.source_snapshot?.sha256 ?? null,
          source_url: observationsSource?.source_snapshot?.source_url ?? null,
        },
      },
      semantics:
        "Observed record co-occurrence between Chicago IUCR codes and the Chicago-published FBI field does not establish semantic equivalence.",
      items: pairs.map((pair) => ({
        source: {
          system_id: "chicago-iucr",
          code: pair.iucr,
          primary_description: pair.code?.primary_description ?? null,
          description: pair.code?.secondary_description ?? null,
        },
        target: {
          system_id: "chicago-fbi-field",
          code: pair.fbi,
        },
        relationship_type: "observed_association",
        observed_record_count: pair.count,
        evidence_type: "observed_records",
        semantics:
          "Co-occurrence in Chicago records; this is not a semantic equivalence assertion.",
      })),
    };
    const url = URL.createObjectURL(
      new Blob([JSON.stringify(payload, null, 2)], {
        type: "application/json;charset=utf-8",
      }),
    );
    const anchor = document.createElement("a");
    const retrievedDate =
      manifest?.retrieved_at?.slice(0, 10).replace(/-/g, "") ?? "snapshot";
    anchor.href = url;
    anchor.download = `chicago-observed-crosswalk-${retrievedDate}-filtered.json`;
    anchor.click();
    URL.revokeObjectURL(url);
  };
  const exportEvidenceCsv = () => {
    const source = manifest?.sources?.chicago_crime_observations;
    const semantics =
      "Grouped Chicago record co-occurrence; this does not establish semantic equivalence.";
    const columns = [
      "iucr",
      "primary_description",
      "secondary_description",
      "chicago_published_fbi_code",
      "reporting_year",
      "grouped_records",
      "evidence_type",
      "relationship_semantics",
      "source_dataset_id",
      "source_aggregation",
      "source_snapshot_file",
      "source_sha256",
      "source_url",
      "filter_query",
      "row_limit",
      "retrieved_at",
    ];
    const rows = evidenceRows.map((observation) => {
      const classification = catalogByCode.get(observation.iucr);
      return [
        observation.iucr,
        classification?.primary_description,
        classification?.secondary_description,
        observation.fbi_code,
        observation.year,
        observation.records,
        "observed_records",
        semantics,
        source?.dataset_id,
        source?.aggregation,
        source?.source_snapshot?.file,
        source?.source_snapshot?.sha256,
        source?.source_snapshot?.source_url,
        q.trim() || null,
        2500,
        manifest?.retrieved_at,
      ];
    });
    const csvCell = (value: unknown) =>
      `"${String(value ?? "").replace(/"/g, '""')}"`;
    const csv = [columns, ...rows]
      .map((row) => row.map(csvCell).join(","))
      .join("\r\n");
    const url = URL.createObjectURL(
      new Blob([csv], { type: "text/csv;charset=utf-8" }),
    );
    const anchor = document.createElement("a");
    const retrievedDate =
      manifest?.retrieved_at?.slice(0, 10).replace(/-/g, "") ?? "snapshot";
    anchor.href = url;
    anchor.download = `chicago-observation-evidence-${retrievedDate}-filtered.csv`;
    anchor.click();
    URL.revokeObjectURL(url);
  };
  const exportEvidenceJson = () => {
    const source = manifest?.sources?.chicago_crime_observations;
    const payload = {
      export_type: "chicago_observation_evidence",
      schema_version: 1,
      generated_at: new Date().toISOString(),
      filters: { query: q.trim() || null, row_limit: 2500 },
      retrieved_at: manifest?.retrieved_at ?? null,
      provenance: {
        dataset_id: source?.dataset_id ?? null,
        aggregation: source?.aggregation ?? null,
        snapshot_file: source?.source_snapshot?.file ?? null,
        sha256: source?.source_snapshot?.sha256 ?? null,
        source_url: source?.source_snapshot?.source_url ?? null,
      },
      semantics:
        "Grouped Chicago record co-occurrence by IUCR, Chicago-published FBI field, and reporting year; this does not establish semantic equivalence.",
      items: evidenceRows.map((observation) => {
        const classification = catalogByCode.get(observation.iucr);
        return {
          iucr: observation.iucr,
          primary_description: classification?.primary_description ?? null,
          secondary_description: classification?.secondary_description ?? null,
          chicago_published_fbi_code: observation.fbi_code,
          reporting_year: observation.year,
          grouped_records: observation.records,
          evidence_type: "observed_records",
          relationship_semantics:
            "Observed record co-occurrence; this is not a semantic equivalence assertion.",
        };
      }),
    };
    const url = URL.createObjectURL(
      new Blob([JSON.stringify(payload, null, 2)], {
        type: "application/json;charset=utf-8",
      }),
    );
    const anchor = document.createElement("a");
    const retrievedDate =
      manifest?.retrieved_at?.slice(0, 10).replace(/-/g, "") ?? "snapshot";
    anchor.href = url;
    anchor.download = `chicago-observation-evidence-${retrievedDate}-filtered.json`;
    anchor.click();
    URL.revokeObjectURL(url);
  };

  return (
    <main className="research-page">
      <header className="research-top">
        <Link className="back-link" href="/">
          <ArrowLeft size={14} /> Atlas
        </Link>
        <div className="brand compact">
          <div className="brandmark" />
          <div>
            <strong>Crime Taxonomy</strong>
            <small>Research workspace</small>
          </div>
        </div>
        <nav>
          <Link href="/explore">Explore</Link>
          <Link href="/nibrs">NIBRS 2025.0</Link>
          <Link href="/crosswalk">Crosswalk</Link>
          <Link href="/ambiguities">Ambiguities</Link>
          <Link href="/sources">Sources</Link>
        </nav>
      </header>
      <div className="research-wrap">
        <div className="eyebrow">
          Chicago source records · research workspace
        </div>
        <h1>{title}</h1>
        <p className="research-intro">
          Browse the downloaded official catalog and grouped record
          observations. Observed Chicago field associations are evidence of
          co-occurrence, not verified equivalence mappings.
        </p>

        {route === "explore" && (
          <>
            <div className="research-actions">
              <ResearchSearch value={q} onChange={setQ} />
              <button
                className="research-button"
                onClick={exportCatalogCsv}
                disabled={catalog.length === 0}
              >
                <Download size={14} /> Export filtered catalog CSV
              </button>
            </div>
            <div className="research-meta">
              {plural.format(filteredCatalog.length)} of{" "}
              {plural.format(catalog.length)} current IUCR catalog entries
            </div>
            <div className="table-scroll">
              <table>
                <thead>
                  <tr>
                    <th>IUCR code</th>
                    <th>Primary description</th>
                    <th>Secondary description</th>
                    <th>Index</th>
                    <th>Status</th>
                  </tr>
                </thead>
                <tbody>
                  {filteredCatalog.map((d) => (
                    <tr key={d.iucr}>
                      <td className="mono">
                        <Link href={`/classification/${d.iucr}`}>{d.iucr}</Link>
                      </td>
                      <td>{d.primary_description}</td>
                      <td>{d.secondary_description}</td>
                      <td>{d.index_code}</td>
                      <td>{d.active ? "Active" : "Inactive"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </>
        )}

        {(route === "crosswalk" ||
          route === "ambiguities" ||
          route === "evidence") && (
          <>
            <div className="research-actions">
              <ResearchSearch value={q} onChange={setQ} />
              <div style={{ display: "flex", gap: 8 }}>
                {route === "crosswalk" && (
                  <Link className="research-button" href="/crosswalk/matrix">
                    Open sparse matrix view
                  </Link>
                )}
                {route === "crosswalk" && path[1] === "matrix" && (
                  <Link className="research-button" href="/crosswalk">
                    Open flow inventory
                  </Link>
                )}
                <button
                  className="research-button"
                  onClick={() =>
                    route === "evidence"
                      ? exportEvidenceCsv()
                      : exportCsv(pairs, `${route}-observations.csv`)
                  }
                >
                  <Download size={14} />
                  {route === "evidence" ? "Export evidence CSV" : "Export CSV"}
                </button>
                {route === "evidence" && (
                  <button
                    className="research-button"
                    onClick={exportEvidenceJson}
                  >
                    <Download size={14} /> Export JSON
                  </button>
                )}
                {route === "crosswalk" && (
                  <button
                    className="research-button"
                    onClick={exportCrosswalkJson}
                  >
                    <Download size={14} /> Export JSON
                  </button>
                )}
              </div>
            </div>
            <div className="research-meta">
              {plural.format(pairs.length)} observed IUCR / Chicago FBI code
              pairs · {plural.format(observations.length)} IUCR/code/year groups
            </div>
            {route === "ambiguities" && (
              <div className="notice">
                <b>Scope of this view</b>
                <span>
                  Multiple Chicago-published FBI field values per IUCR are
                  highlighted as divergent observations. The source data alone
                  cannot label these as ambiguous, conflicting, or incorrect
                  mappings.
                </span>
              </div>
            )}
            {route === "evidence" && (
              <div className="notice">
                <b>Evidence type: observed records</b>
                <span>
                  Each value is a grouped source-row count for one IUCR,
                  Chicago-published FBI field, and reporting year. No
                  incident-level records are displayed.
                </span>
              </div>
            )}
            <div className="table-scroll">
              <table>
                <thead>
                  <tr>
                    {route === "evidence" ? (
                      <>
                        <th>IUCR</th>
                        <th>Catalog label</th>
                        <th>Chicago FBI field</th>
                        <th>Year</th>
                        <th>Grouped records</th>
                      </>
                    ) : (
                      <>
                        <th>IUCR</th>
                        <th>Catalog label</th>
                        <th>Chicago FBI field</th>
                        <th>Observed records</th>
                        <th>Evidence semantics</th>
                      </>
                    )}
                  </tr>
                </thead>
                <tbody>
                  {route === "evidence"
                    ? evidenceRows.map((o, i) => (
                        <tr key={`${o.iucr}-${o.fbi_code}-${o.year}-${i}`}>
                          <td className="mono">
                            <Link href={`/classification/${o.iucr}`}>
                              {o.iucr}
                            </Link>
                          </td>
                          <td>
                            {catalogByCode.get(o.iucr)?.primary_description} ·{" "}
                            {catalogByCode.get(o.iucr)?.secondary_description}
                          </td>
                          <td className="mono">{o.fbi_code}</td>
                          <td>{o.year}</td>
                          <td>{plural.format(o.records)}</td>
                        </tr>
                      ))
                    : pairs
                        .slice(0, route === "ambiguities" ? 150 : 1000)
                        .filter(
                          (row) =>
                            route !== "ambiguities" ||
                            pairs.filter((p) => p.iucr === row.iucr).length > 1,
                        )
                        .map((row, i) => (
                          <tr key={`${row.iucr}-${row.fbi}-${i}`}>
                            <td className="mono">
                              <Link href={`/classification/${row.iucr}`}>
                                {row.iucr}
                              </Link>
                            </td>
                            <td>
                              {row.code?.primary_description} ·{" "}
                              {row.code?.secondary_description}
                            </td>
                            <td className="mono">{row.fbi}</td>
                            <td>{plural.format(row.count)}</td>
                            <td>
                              <span className="pill-observed">
                                Observed association
                              </span>
                            </td>
                          </tr>
                        ))}
                </tbody>
              </table>
            </div>
            {route === "crosswalk" && path[1] === "matrix" && (
              <p className="research-note">
                This table is a sparse matrix listing; blank cells are not
                equivalence claims and are not rendered as zero-confidence
                mappings.
              </p>
            )}
          </>
        )}

        {route === "compare" && (
          <>
            <div className="compare-picks">
              <label>
                Classification A
                <select
                  value={left}
                  onChange={(e) => updateComparison("left", e.target.value)}
                >
                  {catalog.map((d) => (
                    <option key={d.iucr} value={d.iucr}>
                      {d.iucr} · {d.secondary_description}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                Classification B
                <select
                  value={right}
                  onChange={(e) => updateComparison("right", e.target.value)}
                >
                  {catalog.map((d) => (
                    <option key={d.iucr} value={d.iucr}>
                      {d.iucr} · {d.secondary_description}
                    </option>
                  ))}
                </select>
              </label>
            </div>
            <div className="compare-grid">
              {[left, right].map((value, i) => {
                const d = catalogByCode.get(value);
                return (
                  <section key={`${i}-${value}`}>
                    <span className="node-kind">
                      Chicago IUCR · {d?.active ? "Active" : "Inactive"}
                    </span>
                    <h2 className="mono">{value}</h2>
                    <p>
                      {d?.primary_description} — {d?.secondary_description}
                    </p>
                    <div className="meta-row">
                      <span>Index class</span>
                      <b>{d?.index_code === "I" ? "Index" : "Non-index"}</b>
                    </div>
                    <div className="meta-row">
                      <span>Observed Chicago records</span>
                      <b>{plural.format(recordsFor(value))}</b>
                    </div>
                    <Link
                      className="external"
                      href={`/classification/${value}`}
                    >
                      Open classification profile ↗
                    </Link>
                  </section>
                );
              })}
            </div>
            <p className="research-note">
              This comparison presents source attributes side by side. It does
              not infer equivalence, severity, or a legal relationship.
            </p>
          </>
        )}

        {route === "classification" && (
          <>
            {code ? (
              <>
                <span className="node-kind">
                  Chicago IUCR classification ·{" "}
                  {code.active ? "Active" : "Inactive"}
                </span>
                <h2 className="profile-code">{code.iucr}</h2>
                <h2 className="profile-label">
                  {code.primary_description}
                  <br />
                  <span>{code.secondary_description}</span>
                </h2>
                <div className="profile-metadata">
                  <div className="meta-row">
                    <span>Index classification</span>
                    <b>{code.index_code === "I" ? "Index" : "Non-index"}</b>
                  </div>
                  <div className="meta-row">
                    <span>Active in current catalog</span>
                    <b>{code.active ? "Yes" : "No"}</b>
                  </div>
                  <div className="meta-row">
                    <span>Observed grouped records</span>
                    <b>{plural.format(recordsFor(code.iucr))}</b>
                  </div>
                </div>
                <h3>Observed Chicago FBI field associations</h3>
                <div className="table-scroll">
                  <table>
                    <thead>
                      <tr>
                        <th>Field value</th>
                        <th>Year</th>
                        <th>Grouped records</th>
                      </tr>
                    </thead>
                    <tbody>
                      {associated.map((o, i) => (
                        <tr key={`${o.fbi_code}-${o.year}-${i}`}>
                          <td className="mono">{o.fbi_code}</td>
                          <td>{o.year}</td>
                          <td>{plural.format(o.records)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                <div className="notice">
                  <b>Association, not equivalence</b>
                  <span>
                    The city record contains these codes together. This does not
                    establish matching official definitions with FBI UCR/SRS or
                    NIBRS.
                  </span>
                </div>
              </>
            ) : (
              <p>
                IUCR code not found in this source snapshot.{" "}
                <Link href="/explore">Browse the catalog</Link>.
              </p>
            )}
          </>
        )}

        {route === "changes" && (
          <Unavailable
            title="No comparable release history loaded"
            detail="The current import contains a retrieved source snapshot, but a second versioned official release and documented effective dates are needed before changes can be described."
          />
        )}
        {route === "sources" && (
          <>
            <SourceRecord
              title="Chicago Police Department IUCR Codes"
              url="https://data.cityofchicago.org/d/c7ck-438e"
              note={`${catalog.length} catalog rows are included in the current normalized source snapshot.`}
            />
            <SourceRecord
              title="Chicago Crimes — 2001 to Present"
              url="https://data.cityofchicago.org/d/ijzp-q8t2"
              note={`${observations.length} grouped observations are included. Only classification fields and counts were requested.`}
            />
            <SourceRecord
              title="FBI NIBRS technical specifications"
              url="https://le.fbi.gov/informational-tools/ucr/ucr-technical-specifications-user-manuals-and-data-tools"
              note="Separate official 2025.0 release imported with 81 offense codes and 79 available definitions. Browse NIBRS for code-level detail."
            />
            <SourceRecord
              title="FBI UCR program"
              url="https://www.fbi.gov/how-we-can-help-you/more-fbi-services-and-information/ucr"
              note="Official program source registered; SRS classifications and historical relationships are not yet imported."
            />
          </>
        )}
        {route === "methodology" && (
          <div className="methodology">
            <h2>How to read the current graph</h2>
            <p>
              <b>Hierarchy:</b> IUCR classifications are grouped under their
              published primary description. This is catalog membership, not a
              legal offense hierarchy.
            </p>
            <p>
              <b>Observed association:</b> Counts come from a server-side
              aggregate of records sharing IUCR, Chicago-published FBI code, and
              year. Each row is traceable to the public Chicago dataset snapshot
              in the source manifest.
            </p>
            <p>
              <b>Namespace separation:</b> The city field labeled FBI is treated
              as Chicago-published data. It is not merged with FBI SRS or NIBRS
              concepts based on code shape.
            </p>
            <p>
              <b>Uncertainty:</b> No reviewed crosswalks, definition-based
              candidates, official UCR/SRS release data, or validated conflict
              determinations are currently loaded. Missing mappings are not
              filled with inferred edges.
            </p>
            <p>
              <b>Reproducibility:</b> Run <code>make ingest</code> to query
              official sources. Snapshot hashes and retrieval times are recorded
              in <code>data/manifests/latest.json</code>.
            </p>
          </div>
        )}
        {![
          "explore",
          "crosswalk",
          "ambiguities",
          "evidence",
          "compare",
          "classification",
          "changes",
          "sources",
          "methodology",
        ].includes(route) && (
          <Unavailable
            title="Workspace not found"
            detail="Choose an available research workspace below."
          />
        )}
        <div className="research-footer-links">
          <Link href="/explore">Taxonomy</Link>
          <Link href="/crosswalk">Crosswalk</Link>
          <Link href="/evidence">Evidence</Link>
          <Link href="/changes">Changes</Link>
          <Link href="/methodology">Methodology</Link>
        </div>
        <CityDisclaimer />
      </div>
    </main>
  );
}

function ResearchSearch({
  value,
  onChange,
}: {
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <label className="research-search">
      <Search size={14} />
      <input
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder="Filter codes and descriptions"
        aria-label="Filter classifications"
      />
    </label>
  );
}
function SourceRecord({
  title,
  url,
  note,
}: {
  title: string;
  url: string;
  note: string;
}) {
  return (
    <article className="source-record">
      <div>
        <span className="pill-observed">Official source</span>
        <h2>{title}</h2>
        <p>{note}</p>
      </div>
      <a href={url} target="_blank" rel="noreferrer">
        Open source ↗
      </a>
    </article>
  );
}
function Unavailable({ title, detail }: { title: string; detail: string }) {
  return (
    <div className="unavailable">
      <span className="node-kind">Evidence coverage boundary</span>
      <h2>{title}</h2>
      <p>{detail}</p>
    </div>
  );
}
