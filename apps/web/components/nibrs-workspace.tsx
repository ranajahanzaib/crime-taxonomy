"use client";

import CityDisclaimer from "@/components/city-disclaimer";
import { ArrowLeft, Download, Search } from "lucide-react";
import Link from "next/link";
import { useEffect, useMemo, useState } from "react";

type Offense = {
  namespace: string;
  release: string;
  code: string;
  name: string;
  group: "A" | "B";
  category: string;
  crime_against: string | null;
  federal_tribal_only: boolean;
  definition: string | null;
  definition_section: string | null;
  official_definition_available: boolean;
  source_url: string;
  status?: string;
  converted_to?: string;
  source_note?: string;
};

export default function NibrsWorkspace({ code }: { code?: string }) {
  const [offenses, setOffenses] = useState<Offense[]>([]);
  const [query, setQuery] = useState("");
  const [group, setGroup] = useState("all");
  useEffect(() => {
    fetch("/data/nibrs.json")
      .then((response) => response.json())
      .then(setOffenses)
      .catch(() => setOffenses([]));
  }, []);
  const selected = offenses.find((offense) => offense.code === code);
  const filtered = useMemo(
    () =>
      offenses.filter(
        (offense) =>
          (group === "all" || offense.group === group) &&
          `${offense.code} ${offense.name} ${offense.category} ${offense.definition ?? ""}`
            .toLowerCase()
            .includes(query.toLowerCase()),
      ),
    [offenses, group, query],
  );
  const exportCsv = () => {
    const header = [
      "namespace",
      "release",
      "code",
      "name",
      "group",
      "category",
      "crime_against",
      "federal_tribal_only",
      "converted_to",
      "definition",
      "definition_section",
      "official_definition_available",
      "source_note",
      "status",
      "source_url",
    ];
    const rows = filtered.map((item) => [
      item.namespace,
      item.release,
      item.code,
      item.name,
      item.group,
      item.category,
      item.crime_against ?? "",
      String(item.federal_tribal_only),
      item.converted_to ?? "",
      item.definition ?? "",
      item.definition_section ?? "",
      String(item.official_definition_available),
      item.source_note ?? "",
      item.status ?? "",
      item.source_url,
    ]);
    const escape = (value: string) => `"${value.replaceAll('"', '""')}"`;
    const content = [header, ...rows]
      .map((row) => row.map((value) => escape(String(value))).join(","))
      .join("\n");
    const url = URL.createObjectURL(
      new Blob([content], { type: "text/csv;charset=utf-8" }),
    );
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = "fbi-nibrs-2025.0.csv";
    anchor.click();
    URL.revokeObjectURL(url);
  };

  return (
    <main className="research-page">
      <header className="research-top">
        <Link className="back-link" href="/explore">
          <ArrowLeft size={14} /> Taxonomy
        </Link>
        <div className="brand compact">
          <div className="brandmark" />
          <div>
            <strong>Crime Taxonomy</strong>
            <small>FBI NIBRS · 2025.0</small>
          </div>
        </div>
        <nav>
          <Link href="/">Atlas</Link>
          <Link href="/sources">Sources</Link>
          <Link href="/methodology">Methodology</Link>
        </nav>
      </header>
      <div className="research-wrap">
        <div className="eyebrow">
          Federal Bureau of Investigation · official release
        </div>
        <h1>
          {selected
            ? `${selected.code} · ${selected.name}`
            : "NIBRS offense catalog"}
        </h1>
        {selected ? (
          <>
            <p className="research-intro">
              FBI National Incident-Based Reporting System offense
              classification, taxonomy release 2025.0.
            </p>
            <div className="profile-metadata">
              <div className="meta-row">
                <span>Category</span>
                <b>{selected.category}</b>
              </div>
              <div className="meta-row">
                <span>Reporting group</span>
                <b>Group {selected.group}</b>
              </div>
              <div className="meta-row">
                <span>Crime against</span>
                <b>
                  {selected.crime_against ?? "Not specified in the listing"}
                </b>
              </div>
              <div className="meta-row">
                <span>Federal/tribal reporting only</span>
                <b>{selected.federal_tribal_only ? "Yes" : "No"}</b>
              </div>
              {selected.converted_to && (
                <div className="meta-row">
                  <span>Manual status</span>
                  <b>Converted to {selected.converted_to} for reporting</b>
                </div>
              )}
            </div>
            <section className="nibrs-definition">
              <span className="node-kind">
                Official definition ·{" "}
                {selected.definition_section ?? "not separately provided"}
              </span>
              <p>
                {selected.definition ??
                  "The 2025.0 manual does not provide a separate definition for this converted code."}
              </p>
            </section>
            {selected.source_note && (
              <div className="notice">
                <b>Manual note</b>
                <span>{selected.source_note}</span>
              </div>
            )}
            <p className="source-cite">
              <a href={selected.source_url} target="_blank" rel="noreferrer">
                Open the FBI 2025.0 NIBRS User Manual ↗
              </a>
            </p>
            <Link className="research-button" href="/nibrs">
              Return to the NIBRS catalog
            </Link>
          </>
        ) : (
          <>
            <p className="research-intro">
              Browse official FBI NIBRS offense codes, reporting groups,
              categories, crime-against classification, and definitions from the
              2025.0 User Manual.
            </p>
            <div className="notice">
              <b>Separate namespace</b>
              <span>
                This release is not crosswalked to Chicago IUCR or the
                Chicago-published FBI field. Similar code strings or labels do
                not establish equivalence.
              </span>
            </div>
            <div className="nibrs-tools">
              <label className="research-search">
                <Search size={14} />
                <input
                  value={query}
                  onChange={(event) => setQuery(event.target.value)}
                  placeholder="Search NIBRS codes, names, categories, definitions"
                  aria-label="Search NIBRS classifications"
                />
              </label>
              <select
                value={group}
                onChange={(event) => setGroup(event.target.value)}
                aria-label="Filter by NIBRS group"
              >
                <option value="all">All groups</option>
                <option value="A">Group A</option>
                <option value="B">Group B</option>
              </select>
              <button className="research-button" onClick={exportCsv}>
                <Download size={14} /> Export filtered CSV
              </button>
            </div>
            <div className="research-meta">
              {filtered.length} of {offenses.length} offense codes · 2025.0 ·
              source snapshot recorded in the manifest
            </div>
            {offenses.length === 0 ? (
              <div className="unavailable">
                <h2>NIBRS release data is not available</h2>
                <p>
                  Run <code>make ingest</code> to acquire and validate the FBI
                  manual.
                </p>
              </div>
            ) : (
              <div className="table-scroll">
                <table>
                  <thead>
                    <tr>
                      <th>Code</th>
                      <th>Offense</th>
                      <th>Category</th>
                      <th>Group</th>
                      <th>Crime against</th>
                      <th>Official definition</th>
                    </tr>
                  </thead>
                  <tbody>
                    {filtered.map((item) => (
                      <tr key={item.code}>
                        <td className="mono">
                          <Link href={`/nibrs/${item.code}`}>{item.code}</Link>
                          {item.converted_to && (
                            <small className="subtle-cell">
                              {" "}
                              → {item.converted_to}
                            </small>
                          )}
                        </td>
                        <td>
                          {item.name}
                          {item.federal_tribal_only && (
                            <small className="subtle-cell">
                              Federal/tribal reporting only
                            </small>
                          )}
                        </td>
                        <td>{item.category}</td>
                        <td>{item.group}</td>
                        <td>{item.crime_against ?? "Not specified"}</td>
                        <td>
                          {item.definition ??
                            item.source_note ??
                            "No separate definition in this release."}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            <p className="source-cite">
              <a
                href="https://le.fbi.gov/file-repository/nibrs-user-manual-2025-0-062625.pdf"
                target="_blank"
                rel="noreferrer"
              >
                Source: FBI 2025.0 NIBRS User Manual, §§2.3–2.4 ↗
              </a>
            </p>
          </>
        )}
        <CityDisclaimer />
      </div>
    </main>
  );
}
