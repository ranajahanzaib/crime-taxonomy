"use client";

import CityDisclaimer from "@/components/city-disclaimer";
import { ArrowLeft, Download, Search } from "lucide-react";
import Link from "next/link";
import { useEffect, useMemo, useState } from "react";

type Metric = {
  iucr: string;
  observed_records_with_fbi_code: number;
  records_missing_fbi_code: number;
  total_records_with_iucr: number;
  usable_fbi_code_coverage: number | null;
  distinct_fbi_codes: number;
  most_frequent_fbi_code: string | null;
  most_frequent_code_records: number;
  most_frequent_code_share: number | null;
  mapping_entropy_bits: number | null;
  first_observed_year: number | null;
  last_observed_year: number | null;
  dominant_code_year_stability: number | null;
  years_with_usable_code: number;
};
type Catalog = {
  iucr: string;
  primary_description: string;
  secondary_description: string;
};
const number = new Intl.NumberFormat("en-US");
const pct = (value: number | null) =>
  value === null ? "—" : `${(value * 100).toFixed(1)}%`;

export default function AmbiguityWorkspace() {
  const [metrics, setMetrics] = useState<Metric[]>([]);
  const [catalog, setCatalog] = useState<Catalog[]>([]);
  const [query, setQuery] = useState("");
  const [scope, setScope] = useState("all");
  const [sort, setSort] = useState("entropy");
  useEffect(() => {
    Promise.all([
      fetch("/data/association_metrics.json").then((r) => r.json()),
      fetch("/data/iucr.json").then((r) => r.json()),
    ])
      .then(([analysis, classifications]) => {
        setMetrics(analysis);
        setCatalog(classifications);
      })
      .catch(() => {});
  }, []);
  const catalogByCode = useMemo(
    () => new Map(catalog.map((item) => [item.iucr, item])),
    [catalog],
  );
  const sorted = useMemo(() => {
    const rows = metrics.filter((row) => {
      const label = catalogByCode.get(row.iucr);
      const matchesQuery =
        `${row.iucr} ${label?.primary_description ?? ""} ${label?.secondary_description ?? ""}`
          .toLowerCase()
          .includes(query.toLowerCase());
      return (
        matchesQuery &&
        (scope === "all" ||
          (scope === "divergent" && row.distinct_fbi_codes > 1) ||
          (scope === "missing" && row.records_missing_fbi_code > 0) ||
          (scope === "unobserved" && row.total_records_with_iucr === 0))
      );
    });
    rows.sort((a, b) =>
      sort === "missing"
        ? b.records_missing_fbi_code - a.records_missing_fbi_code
        : sort === "coverage"
          ? (a.usable_fbi_code_coverage ?? -1) -
            (b.usable_fbi_code_coverage ?? -1)
          : (b.mapping_entropy_bits ?? -1) - (a.mapping_entropy_bits ?? -1),
    );
    return rows;
  }, [metrics, catalogByCode, query, scope, sort]);
  const counts = useMemo(
    () => ({
      totalObserved: metrics.reduce(
        (sum, row) => sum + row.total_records_with_iucr,
        0,
      ),
      recordsWithFbi: metrics.reduce(
        (sum, row) => sum + row.observed_records_with_fbi_code,
        0,
      ),
      recordsMissingFbi: metrics.reduce(
        (sum, row) => sum + row.records_missing_fbi_code,
        0,
      ),
      divergentCodes: metrics.filter((row) => row.distinct_fbi_codes > 1)
        .length,
      codesWithObservations: metrics.filter(
        (row) => row.total_records_with_iucr > 0,
      ).length,
    }),
    [metrics],
  );
  const exportCsv = () => {
    const keys: (keyof Metric)[] = [
      "iucr",
      "observed_records_with_fbi_code",
      "records_missing_fbi_code",
      "total_records_with_iucr",
      "usable_fbi_code_coverage",
      "distinct_fbi_codes",
      "most_frequent_fbi_code",
      "most_frequent_code_share",
      "mapping_entropy_bits",
      "first_observed_year",
      "last_observed_year",
      "dominant_code_year_stability",
      "years_with_usable_code",
    ];
    const csv = [
      keys.join(","),
      ...sorted.map((row) =>
        keys.map((key) => String(row[key] ?? "")).join(","),
      ),
    ].join("\n");
    const url = URL.createObjectURL(
      new Blob([csv], { type: "text/csv;charset=utf-8" }),
    );
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = "chicago-iucr-observation-analysis.csv";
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
            <small>Observed association analysis</small>
          </div>
        </div>
        <nav>
          <Link href="/explore">Explore</Link>
          <Link href="/nibrs">NIBRS 2025.0</Link>
          <Link href="/crosswalk">Crosswalk</Link>
        </nav>
      </header>
      <div className="research-wrap">
        <div className="eyebrow">
          Chicago records · grouped source observations
        </div>
        <h1>Association dispersion</h1>
        <p className="research-intro">
          Explore how each IUCR code co-occurs with the Chicago-published FBI
          field across the downloaded records. Dispersion and missing field
          values describe reporting patterns in this snapshot; they do not
          establish semantic ambiguity, error, or equivalence.
        </p>
        <div className="analysis-strip">
          <div>
            <b>{number.format(metrics.length)}</b>
            <span>IUCR catalog codes</span>
          </div>
          <div>
            <b>{number.format(counts.codesWithObservations)}</b>
            <span>with source observations</span>
          </div>
          <div>
            <b>{number.format(counts.divergentCodes)}</b>
            <span>with 2+ field values</span>
          </div>
          <div>
            <b>{number.format(counts.recordsMissingFbi)}</b>
            <span>records missing FBI field</span>
          </div>
          <div>
            <b>{number.format(counts.totalObserved)}</b>
            <span>records in denominator</span>
          </div>
        </div>
        <div className="analysis-notice">
          <b>How to interpret these measures</b>
          <span>
            Association share = pair count ÷ IUCR records with a usable Chicago
            FBI code. Usable-code coverage = records with a code ÷ all source
            records carrying that IUCR. Entropy is Shannon H(i) = −Σp log₂(p)
            over observed Chicago FBI field values. A higher value means greater
            dispersion; it is not a mapping-quality score. Year stability is the
            fraction of observed years where the overall most frequent code is
            also the year&apos;s most frequent code. Ties use a deterministic
            code sort.
          </span>
        </div>
        <div className="nibrs-tools">
          <label className="research-search">
            <Search size={14} />
            <input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="Search IUCR codes and catalog labels"
              aria-label="Search IUCR observations"
            />
          </label>
          <select
            value={scope}
            onChange={(event) => setScope(event.target.value)}
            aria-label="Filter analyzed IUCR codes"
          >
            <option value="all">All IUCR codes</option>
            <option value="divergent">Multiple Chicago FBI values</option>
            <option value="missing">Missing FBI field records</option>
            <option value="unobserved">No matched records</option>
          </select>
          <select
            value={sort}
            onChange={(event) => setSort(event.target.value)}
            aria-label="Sort observation analysis"
          >
            <option value="entropy">Highest entropy</option>
            <option value="missing">Most missing FBI values</option>
            <option value="coverage">Lowest usable-code coverage</option>
          </select>
          <button className="research-button" onClick={exportCsv}>
            <Download size={14} /> Export CSV
          </button>
        </div>
        <div className="research-meta">
          Showing {number.format(sorted.length)} classifications · raw source
          snapshot grouped by IUCR, Chicago FBI field, and year; missing field
          counts grouped separately
        </div>
        {metrics.length === 0 ? (
          <div className="unavailable">
            <h2>Analysis data is not available</h2>
            <p>
              Run <code>make ingest</code> to retrieve the grouped observations
              and missing-field counts.
            </p>
          </div>
        ) : (
          <div className="table-scroll analysis-table">
            <table>
              <thead>
                <tr>
                  <th>IUCR</th>
                  <th>Classification</th>
                  <th>FBI field values</th>
                  <th>Entropy</th>
                  <th>Leading association</th>
                  <th>Share</th>
                  <th>Usable coverage</th>
                  <th>Missing FBI</th>
                  <th>Year range</th>
                  <th>Year stability</th>
                </tr>
              </thead>
              <tbody>
                {sorted.map((row) => {
                  const label = catalogByCode.get(row.iucr);
                  return (
                    <tr key={row.iucr}>
                      <td className="mono">
                        <Link href={`/classification/${row.iucr}`}>
                          {row.iucr}
                        </Link>
                      </td>
                      <td>
                        {label?.primary_description} ·{" "}
                        {label?.secondary_description}
                      </td>
                      <td>{row.distinct_fbi_codes}</td>
                      <td className="mono">
                        {row.mapping_entropy_bits === null
                          ? "—"
                          : row.mapping_entropy_bits.toFixed(3)}
                      </td>
                      <td className="mono">
                        {row.most_frequent_fbi_code ?? "—"}
                        <small className="subtle-cell">
                          {number.format(row.most_frequent_code_records)}{" "}
                          records /{" "}
                          {number.format(row.observed_records_with_fbi_code)}{" "}
                          usable
                        </small>
                      </td>
                      <td>{pct(row.most_frequent_code_share)}</td>
                      <td>
                        {pct(row.usable_fbi_code_coverage)}
                        <small className="subtle-cell">
                          {number.format(row.observed_records_with_fbi_code)} /{" "}
                          {number.format(row.total_records_with_iucr)}
                        </small>
                      </td>
                      <td>{number.format(row.records_missing_fbi_code)}</td>
                      <td>
                        {row.first_observed_year ?? "—"}
                        {row.last_observed_year &&
                        row.last_observed_year !== row.first_observed_year
                          ? `–${row.last_observed_year}`
                          : ""}
                      </td>
                      <td>
                        {pct(row.dominant_code_year_stability)}
                        <small className="subtle-cell">
                          {number.format(row.years_with_usable_code)} years
                        </small>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
        <p className="research-note">
          Chicago&apos;s field value remains in its own namespace. This analysis
          does not link the field to the separately cataloged FBI NIBRS 2025.0
          release. <Link href="/nibrs">Browse NIBRS ↗</Link> ·{" "}
          <Link href="/sources">Source registry ↗</Link>
        </p>
        <CityDisclaimer />
      </div>
    </main>
  );
}
