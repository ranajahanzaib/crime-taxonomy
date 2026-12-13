"use client";

import CityDisclaimer from "@/components/city-disclaimer";
import {
  forceLink,
  forceManyBody,
  forceSimulation,
  forceX,
  forceY,
} from "d3-force";
import {
  Crosshair,
  Download,
  Layers3,
  List,
  Menu,
  Minus,
  Plus,
  Search,
  X,
} from "lucide-react";
import Link from "next/link";
import { useEffect, useMemo, useRef, useState } from "react";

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
type ManifestSnapshot = {
  sha256?: string;
  source_url?: string;
  file?: string;
};
type ManifestSource = {
  dataset_id?: string;
  catalog_snapshot?: ManifestSnapshot;
  source_snapshot?: ManifestSnapshot;
};
type SourceManifest = {
  retrieved_at?: string;
  sources?: {
    chicago_iucr_catalog?: ManifestSource;
    chicago_crime_observations?: ManifestSource;
  };
};
type Node = {
  id: string;
  kind: "family" | "iucr" | "chicago_fbi";
  label: string;
  x: number;
  y: number;
  color: string;
  record?: IUCR;
  total?: number;
};
type Link = {
  source: string;
  target: string;
  kind: "hierarchy" | "observed";
  count?: number;
};
type Layout =
  "Organic" | "Taxonomy tree" | "Radial atlas" | "Bipartite" | "Ambiguity";
const PALETTE = [
  "#c4f96b",
  "#54e3da",
  "#a78bfa",
  "#ffb86b",
  "#6ea8fe",
  "#f57ca0",
  "#f1dc72",
  "#76d2a4",
];
const colorFor = (s: string) => {
  let h = 0;
  for (const c of s) h = (h * 31 + c.charCodeAt(0)) | 0;
  return PALETTE[Math.abs(h) % PALETTE.length];
};
const layoutOptions: Layout[] = [
  "Organic",
  "Taxonomy tree",
  "Radial atlas",
  "Bipartite",
  "Ambiguity",
];

export default function Atlas() {
  const graphSvgRef = useRef<SVGSVGElement>(null);
  const [catalog, setCatalog] = useState<IUCR[]>([]);
  const [observations, setObservations] = useState<Observation[]>([]);
  const [sourceDate, setSourceDate] = useState("");
  const [sourceManifest, setSourceManifest] = useState<SourceManifest | null>(
    null,
  );
  const [selected, setSelected] = useState<Node | null>(null);
  const [query, setQuery] = useState("");
  const [familyFilter, setFamilyFilter] = useState("All families");
  const [layout, setLayout] = useState<Layout>("Organic");
  const [activeOnly, setActiveOnly] = useState(false);
  const [mappedOnly, setMappedOnly] = useState(false);
  const [showHierarchy, setShowHierarchy] = useState(true);
  const [showObserved, setShowObserved] = useState(true);
  const [labelDensity, setLabelDensity] = useState(38);
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const [drag, setDrag] = useState<{
    x: number;
    y: number;
    px: number;
    py: number;
  } | null>(null);
  const pinchDistanceRef = useRef<number | null>(null);
  const [leftOpen, setLeftOpen] = useState(false);
  const [rightOpen, setRightOpen] = useState(false);
  const [tableOpen, setTableOpen] = useState(false);
  const [focusedNodeId, setFocusedNodeId] = useState<string | null>(null);
  const tableToggleRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    Promise.all([
      fetch("/data/iucr.json").then((r) => r.json()),
      fetch("/data/observations.json").then((r) => r.json()),
      fetch("/data/manifest.json").then((r) => r.json()),
    ])
      .then(
        ([codes, obs, manifest]: [IUCR[], Observation[], SourceManifest]) => {
          setCatalog(codes);
          setObservations(obs);
          setSourceDate(manifest.retrieved_at ?? "");
          setSourceManifest(manifest);
        },
      )
      .catch(() => {});
  }, []);

  const families = useMemo(
    () => [...new Set(catalog.map((d) => d.primary_description))].sort(),
    [catalog],
  );
  const observedCounts = useMemo(() => {
    const pairs = new Map<string, number>();
    for (const row of observations)
      pairs.set(
        `${row.iucr}|${row.fbi_code}`,
        (pairs.get(`${row.iucr}|${row.fbi_code}`) ?? 0) + row.records,
      );
    return pairs;
  }, [observations]);
  const nodesAndLinks = useMemo(() => {
    if (!catalog.length) return { nodes: [] as Node[], links: [] as Link[] };
    const source = catalog.filter(
      (d) =>
        (!activeOnly || d.active) &&
        (familyFilter === "All families" ||
          d.primary_description === familyFilter) &&
        (!mappedOnly ||
          [...observedCounts.keys()].some((k) => k.startsWith(`${d.iucr}|`))),
    );
    const groups = new Map<string, IUCR[]>();
    source.forEach((d) =>
      groups.set(d.primary_description, [
        ...(groups.get(d.primary_description) ?? []),
        d,
      ]),
    );
    const visiblePairs = new Map<string, number>();
    const fbiSet = new Set<string>();
    for (const [key, count] of observedCounts) {
      const [iucr, fbi] = key.split("|");
      if (source.some((d) => d.iucr === iucr)) {
        visiblePairs.set(key, count);
        fbiSet.add(fbi);
      }
    }
    const familiesVisible = [...groups.keys()];
    const nodes: Node[] = [];
    const targets = new Map<string, { x: number; y: number }>();
    const W = 1040,
      H = 700;
    const fbiList = [...fbiSet].sort();
    const familyIndex = new Map(familiesVisible.map((f, i) => [f, i]));
    const familyXY = (i: number) => {
      if (layout === "Taxonomy tree")
        return {
          x: 115 + (i / Math.max(1, familiesVisible.length - 1)) * 620,
          y: 110 + (i % 2) * 40,
        };
      if (layout === "Radial atlas") {
        const a = (i / familiesVisible.length) * Math.PI * 2 - Math.PI / 2;
        return { x: 465 + Math.cos(a) * 210, y: 350 + Math.sin(a) * 210 };
      }
      if (layout === "Bipartite")
        return {
          x: 105,
          y: 82 + (i / Math.max(1, familiesVisible.length - 1)) * 520,
        };
      if (layout === "Ambiguity")
        return { x: 255 + (i % 5) * 102, y: 115 + Math.floor(i / 5) * 122 };
      const cols = Math.max(
        1,
        Math.ceil(Math.sqrt(familiesVisible.length * 1.55)),
      );
      return {
        x: 130 + (i % cols) * 185 + Math.sin(i * 3) * 22,
        y: 110 + Math.floor(i / cols) * 145 + Math.cos(i * 4) * 14,
      };
    };
    for (const [i, family] of familiesVisible.entries()) {
      const center = familyXY(i);
      const fid = `family:${family}`;
      nodes.push({
        id: fid,
        kind: "family",
        label: family,
        ...center,
        color: colorFor(family),
        total: (groups.get(family) ?? []).length,
      });
      targets.set(fid, center);
      const children = groups.get(family) ?? [];
      children.forEach((entry, j) => {
        let x: number, y: number;
        if (layout === "Bipartite") {
          x = 290 + (j % 5) * 22;
          y = 75 + ((j * 79 + i * 23) % 545);
        } else if (layout === "Taxonomy tree") {
          x = center.x + (j / Math.max(1, children.length - 1)) * 240;
          y = 220 + (i % 2) * 210 + (j % 3) * 17;
        } else if (layout === "Radial atlas") {
          const a = j * 2.399 + i;
          const radius = 34 + Math.sqrt(j) * 7;
          x = center.x + Math.cos(a) * radius;
          y = center.y + Math.sin(a) * radius;
        } else if (layout === "Ambiguity") {
          x = center.x + ((j % 3) - 1) * 28;
          y = center.y + ((j % 5) - 2) * 24;
        } else {
          const a = j * 2.399 + i * 0.8;
          const radius = 32 + Math.sqrt(j) * 8;
          x = center.x + Math.cos(a) * radius;
          y = center.y + Math.sin(a) * radius;
        }
        x = Math.max(28, Math.min(W - 28, x));
        y = Math.max(30, Math.min(H - 35, y));
        const id = `iucr:${entry.iucr}`;
        nodes.push({
          id,
          kind: "iucr",
          label: entry.iucr,
          x,
          y,
          color: colorFor(family),
          record: entry,
        });
        targets.set(id, { x, y });
      });
    }
    fbiList.forEach((fbi, i) => {
      const x = layout === "Radial atlas" ? 850 : 845;
      const y = 92 + (i / Math.max(1, fbiList.length - 1)) * 510;
      const id = `fbi:${fbi}`;
      nodes.push({
        id,
        kind: "chicago_fbi",
        label: fbi,
        x,
        y,
        color: "#54e3da",
        total: [...visiblePairs]
          .filter(([k]) => k.endsWith(`|${fbi}`))
          .reduce((a, [, v]) => a + v, 0),
      });
      targets.set(id, { x, y });
    });
    const links: Link[] = [];
    if (showHierarchy)
      for (const node of nodes)
        if (node.kind === "iucr")
          links.push({
            source: `family:${node.record!.primary_description}`,
            target: node.id,
            kind: "hierarchy",
          });
    if (showObserved)
      for (const [key, count] of visiblePairs) {
        const [iucr, fbi] = key.split("|");
        links.push({
          source: `iucr:${iucr}`,
          target: `fbi:${fbi}`,
          kind: "observed",
          count,
        });
      }
    const simNodes = nodes.map((n) => ({ ...n, tx: n.x, ty: n.y }));
    const simLinks = links.map((l) => ({ source: l.source, target: l.target }));
    const simulation = forceSimulation(simNodes)
      .force(
        "links",
        forceLink(simLinks)
          .id((d: any) => d.id)
          .distance((d: any) => (d.source.kind === "family" ? 46 : 100))
          .strength(0.24),
      )
      .force("charge", forceManyBody().strength(-9))
      .force("x", forceX((d: any) => d.tx).strength(0.12))
      .force("y", forceY((d: any) => d.ty).strength(0.12))
      .stop();
    for (let i = 0; i < 100; i++) simulation.tick();
    const positioned = nodes.map((n) => {
      const v: any = simNodes.find((x) => x.id === n.id);
      return {
        ...n,
        x: Math.max(20, Math.min(W - 20, v.x)),
        y: Math.max(20, Math.min(H - 20, v.y)),
      };
    });
    return { nodes: positioned, links };
  }, [
    catalog,
    observedCounts,
    familyFilter,
    activeOnly,
    mappedOnly,
    layout,
    showHierarchy,
    showObserved,
  ]);

  const displayed = useMemo(() => {
    if (!query.trim()) return nodesAndLinks;
    const q = query.toLowerCase();
    const ids = new Set(
      nodesAndLinks.nodes
        .filter((n) =>
          `${n.label} ${n.record?.primary_description ?? ""} ${n.record?.secondary_description ?? ""}`
            .toLowerCase()
            .includes(q),
        )
        .map((n) => n.id),
    );
    const related = new Set(ids);
    nodesAndLinks.links.forEach((l) => {
      if (ids.has(l.source)) related.add(l.target);
      if (ids.has(l.target)) related.add(l.source);
    });
    return {
      nodes: nodesAndLinks.nodes.filter((n) => related.has(n.id)),
      links: nodesAndLinks.links.filter(
        (l) => related.has(l.source) && related.has(l.target),
      ),
    };
  }, [nodesAndLinks, query]);
  const selectedPairCount =
    selected?.kind === "iucr"
      ? [...observedCounts.keys()].filter((k) =>
          k.startsWith(`${selected.label}|`),
        ).length
      : 0;
  const selectedObserved =
    selected?.kind === "iucr"
      ? observations
          .filter((o) => o.iucr === selected.label)
          .reduce((n, o) => n + o.records, 0)
      : 0;
  const selectedAssociations =
    selected?.kind === "iucr"
      ? [...observedCounts.entries()]
          .filter(([key]) => key.startsWith(`${selected.label}|`))
          .map(([key, records]) => ({
            code: key.slice(selected.label.length + 1),
            records,
          }))
          .sort((a, b) => a.code.localeCompare(b.code))
      : [];
  const selectionAnnouncement =
    selected?.kind === "iucr"
      ? `Selected IUCR ${selected.label}, ${selected.record?.secondary_description ?? ""}, primary description ${selected.record?.primary_description ?? ""}, ${selectedPairCount} observed Chicago-published FBI code pair${selectedPairCount === 1 ? "" : "s"}.`
      : selected?.kind === "chicago_fbi"
        ? `Selected Chicago-published FBI field ${selected.label}.`
        : selected?.kind === "family"
          ? `Selected IUCR primary description ${selected.label}, ${selected.total ?? 0} codes.`
          : "";
  const searchNodes = query.trim() ? displayed.nodes.slice(0, 8) : [];

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        document.getElementById("atlas-search")?.focus();
      }
      if (e.key === "Escape") {
        setSelected(null);
        setQuery("");
        setRightOpen(false);
        if (tableOpen) {
          setTableOpen(false);
          requestAnimationFrame(() => tableToggleRef.current?.focus());
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [tableOpen]);

  function exportData() {
    const payload = {
      export_type: "filtered_crime_taxonomy_graph",
      schema_version: 1,
      generated_at: new Date().toISOString(),
      filters: {
        query: query.trim() || null,
        family: familyFilter === "All families" ? null : familyFilter,
        active_only: activeOnly,
        mapped_only: mappedOnly,
        hierarchy_edges: showHierarchy,
        observed_edges: showObserved,
      },
      provenance: {
        retrieved_at: sourceDate || null,
        manifest: sourceManifest,
        relationship_semantics: {
          hierarchy: "IUCR catalog primary-description membership.",
          observed:
            "Chicago record co-occurrence; this does not assert semantic equivalence.",
        },
      },
      nodes: displayed.nodes.map((n) => ({
        id: n.id,
        kind: n.kind,
        label: n.label,
        code: n.kind === "iucr" || n.kind === "chicago_fbi" ? n.label : null,
        primary_description: n.record?.primary_description ?? null,
        secondary_description: n.record?.secondary_description ?? null,
        active: n.record?.active ?? null,
      })),
      relationships: displayed.links.map((l) => ({
        ...l,
        semantics:
          l.kind === "observed"
            ? "Chicago crime records share these codes; this is not an equivalence assertion."
            : "Catalog primary-description membership.",
      })),
    };
    const a = document.createElement("a");
    a.href = URL.createObjectURL(
      new Blob([JSON.stringify(payload, null, 2)], {
        type: "application/json",
      }),
    );
    a.download = "crime-taxonomy-atlas.json";
    a.click();
    URL.revokeObjectURL(a.href);
  }

  function exportGraphMl() {
    const escapeXml = (value: unknown) =>
      String(value ?? "")
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;")
        .replace(/'/g, "&apos;");
    const graphNodes = displayed.nodes.map((node) => {
      const label =
        node.kind === "iucr"
          ? [
              node.record?.primary_description,
              node.record?.secondary_description,
            ]
              .filter(Boolean)
              .join(" — ")
          : node.label;
      return [
        `    <node id="${escapeXml(node.id)}">`,
        `      <data key="node_kind">${escapeXml(node.kind)}</data>`,
        `      <data key="node_label">${escapeXml(label)}</data>`,
        `      <data key="node_code">${escapeXml(node.kind === "iucr" || node.kind === "chicago_fbi" ? node.label : "")}</data>`,
        "    </node>",
      ].join("\n");
    });
    const graphEdges = displayed.links.map((edge, index) =>
      [
        `    <edge id="edge-${index}" source="${escapeXml(edge.source)}" target="${escapeXml(edge.target)}">`,
        `      <data key="relationship_kind">${escapeXml(edge.kind)}</data>`,
        ...(edge.count === undefined
          ? []
          : [
              `      <data key="observed_records">${escapeXml(edge.count)}</data>`,
            ]),
        `      <data key="relationship_semantics">${escapeXml(edge.kind === "observed" ? "Chicago crime records share these codes; this is observed co-occurrence, not semantic equivalence." : "Catalog primary-description membership.")}</data>`,
        "    </edge>",
      ].join("\n"),
    );
    const catalogSource = sourceManifest?.sources?.chicago_iucr_catalog;
    const observationsSource =
      sourceManifest?.sources?.chicago_crime_observations;
    const graphMl = [
      '<?xml version="1.0" encoding="UTF-8"?>',
      '<graphml xmlns="http://graphml.graphdrawing.org/xmlns">',
      '  <key id="source_retrieved_at" for="graph" attr.name="source_retrieved_at" attr.type="string"/>',
      '  <key id="catalog_dataset_id" for="graph" attr.name="catalog_dataset_id" attr.type="string"/>',
      '  <key id="catalog_snapshot_sha256" for="graph" attr.name="catalog_snapshot_sha256" attr.type="string"/>',
      '  <key id="catalog_source_url" for="graph" attr.name="catalog_source_url" attr.type="string"/>',
      '  <key id="observations_dataset_id" for="graph" attr.name="observations_dataset_id" attr.type="string"/>',
      '  <key id="observations_snapshot_sha256" for="graph" attr.name="observations_snapshot_sha256" attr.type="string"/>',
      '  <key id="observations_source_url" for="graph" attr.name="observations_source_url" attr.type="string"/>',
      '  <key id="filter_query" for="graph" attr.name="filter_query" attr.type="string"/>',
      '  <key id="filter_family" for="graph" attr.name="filter_family" attr.type="string"/>',
      '  <key id="filter_active_only" for="graph" attr.name="filter_active_only" attr.type="boolean"/>',
      '  <key id="filter_mapped_only" for="graph" attr.name="filter_mapped_only" attr.type="boolean"/>',
      '  <key id="filter_hierarchy_edges" for="graph" attr.name="filter_hierarchy_edges" attr.type="boolean"/>',
      '  <key id="filter_observed_edges" for="graph" attr.name="filter_observed_edges" attr.type="boolean"/>',
      '  <key id="node_kind" for="node" attr.name="kind" attr.type="string"/>',
      '  <key id="node_label" for="node" attr.name="label" attr.type="string"/>',
      '  <key id="node_code" for="node" attr.name="code" attr.type="string"/>',
      '  <key id="relationship_kind" for="edge" attr.name="relationship_kind" attr.type="string"/>',
      '  <key id="observed_records" for="edge" attr.name="observed_records" attr.type="long"/>',
      '  <key id="relationship_semantics" for="edge" attr.name="semantics" attr.type="string"/>',
      '  <graph id="crime-taxonomy-atlas" edgedefault="undirected">',
      `    <data key="source_retrieved_at">${escapeXml(sourceDate)}</data>`,
      `    <data key="catalog_dataset_id">${escapeXml(catalogSource?.dataset_id)}</data>`,
      `    <data key="catalog_snapshot_sha256">${escapeXml(catalogSource?.catalog_snapshot?.sha256)}</data>`,
      `    <data key="catalog_source_url">${escapeXml(catalogSource?.catalog_snapshot?.source_url)}</data>`,
      `    <data key="observations_dataset_id">${escapeXml(observationsSource?.dataset_id)}</data>`,
      `    <data key="observations_snapshot_sha256">${escapeXml(observationsSource?.source_snapshot?.sha256)}</data>`,
      `    <data key="observations_source_url">${escapeXml(observationsSource?.source_snapshot?.source_url)}</data>`,
      `    <data key="filter_query">${escapeXml(query.trim())}</data>`,
      `    <data key="filter_family">${escapeXml(familyFilter === "All families" ? "" : familyFilter)}</data>`,
      `    <data key="filter_active_only">${activeOnly}</data>`,
      `    <data key="filter_mapped_only">${mappedOnly}</data>`,
      `    <data key="filter_hierarchy_edges">${showHierarchy}</data>`,
      `    <data key="filter_observed_edges">${showObserved}</data>`,
      ...graphNodes,
      ...graphEdges,
      "  </graph>",
      "</graphml>",
    ].join("\n");
    const url = URL.createObjectURL(
      new Blob([graphMl], { type: "application/graphml+xml;charset=utf-8" }),
    );
    const link = document.createElement("a");
    link.href = url;
    link.download = `crime-taxonomy-atlas-${new Date().toISOString().slice(0, 10)}.graphml`;
    link.click();
    URL.revokeObjectURL(url);
  }

  function createExportSvg() {
    if (!graphSvgRef.current) return null;

    const namespace = "http://www.w3.org/2000/svg";
    const svg = graphSvgRef.current.cloneNode(true) as SVGSVGElement;
    svg.setAttribute("xmlns", namespace);
    svg.setAttribute("width", "1040");
    svg.setAttribute("height", "760");
    svg.setAttribute("viewBox", "0 0 1040 760");

    const title = document.createElementNS(namespace, "title");
    title.textContent = "Crime Taxonomy classification atlas";
    const description = document.createElementNS(namespace, "desc");
    const catalogSource = sourceManifest?.sources?.chicago_iucr_catalog;
    const observationsSource =
      sourceManifest?.sources?.chicago_crime_observations;
    description.textContent = `Source snapshot retrieved ${sourceDate || "date unavailable"}. IUCR catalog ${catalogSource?.dataset_id ?? "dataset unavailable"} SHA-256 ${catalogSource?.catalog_snapshot?.sha256 ?? "unavailable"} (${catalogSource?.catalog_snapshot?.source_url ?? "source URL unavailable"}); grouped observations ${observationsSource?.dataset_id ?? "dataset unavailable"} SHA-256 ${observationsSource?.source_snapshot?.sha256 ?? "unavailable"} (${observationsSource?.source_snapshot?.source_url ?? "source URL unavailable"}). IUCR classifications are connected to Chicago-published FBI field values when they co-occur in records. Observed co-occurrence does not establish semantic equivalence.`;
    svg.prepend(description);
    svg.prepend(title);

    const background = document.createElementNS(namespace, "rect");
    background.setAttribute("width", "1040");
    background.setAttribute("height", "760");
    background.setAttribute("fill", "#111419");
    svg.insertBefore(background, svg.children[2] ?? null);

    const legend = document.createElementNS(namespace, "g");
    legend.setAttribute("font-family", "Arial, sans-serif");
    legend.setAttribute("font-size", "12");
    legend.setAttribute("fill", "#b9c0c9");
    legend.setAttribute("transform", "translate(28 724)");
    const addLegendText = (x: number, label: string) => {
      const text = document.createElementNS(namespace, "text");
      text.setAttribute("x", String(x));
      text.setAttribute("y", "4");
      text.textContent = label;
      legend.append(text);
    };
    const addLegendLine = (x: number, color: string, dash?: string) => {
      const line = document.createElementNS(namespace, "line");
      line.setAttribute("x1", String(x));
      line.setAttribute("x2", String(x + 22));
      line.setAttribute("y1", "0");
      line.setAttribute("y2", "0");
      line.setAttribute("stroke", color);
      line.setAttribute("stroke-width", "2");
      if (dash) line.setAttribute("stroke-dasharray", dash);
      legend.append(line);
    };

    addLegendLine(0, "#c4f96b");
    addLegendText(30, "IUCR classification");
    addLegendLine(205, "#54e3da");
    addLegendText(235, "Chicago FBI field");
    addLegendLine(410, "#535b66");
    addLegendText(440, "Catalog family");
    addLegendLine(590, "#54e3da", "4 4");
    addLegendText(620, "Observed co-occurrence · not equivalence");
    svg.append(legend);

    const sourceNote = document.createElementNS(namespace, "text");
    sourceNote.setAttribute("x", "28");
    sourceNote.setAttribute("y", "754");
    sourceNote.setAttribute("fill", "#b9c0c9");
    sourceNote.setAttribute("font-family", "Arial, sans-serif");
    sourceNote.setAttribute("font-size", "10");
    sourceNote.textContent = `Snapshot retrieved ${sourceDate || "date unavailable"} · Chicago datasets c7ck-438e and ijzp-q8t2 · observed co-occurrence is not equivalence.`;
    svg.append(sourceNote);

    return svg;
  }

  function exportSvg() {
    const svg = createExportSvg();
    if (!svg) return;
    const serialized = new XMLSerializer().serializeToString(svg);
    const url = URL.createObjectURL(
      new Blob([serialized], { type: "image/svg+xml;charset=utf-8" }),
    );
    const link = document.createElement("a");
    link.href = url;
    link.download = `crime-taxonomy-atlas-${new Date().toISOString().slice(0, 10)}.svg`;
    link.click();
    URL.revokeObjectURL(url);
  }

  function exportPng() {
    const svg = createExportSvg();
    if (!svg) return;
    const width = 3120;
    const height = 2280;
    svg.setAttribute("width", String(width));
    svg.setAttribute("height", String(height));
    const svgUrl = URL.createObjectURL(
      new Blob([new XMLSerializer().serializeToString(svg)], {
        type: "image/svg+xml;charset=utf-8",
      }),
    );
    const image = new Image();
    image.onerror = () => URL.revokeObjectURL(svgUrl);
    image.onload = () => {
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
      const context = canvas.getContext("2d");
      if (!context) {
        URL.revokeObjectURL(svgUrl);
        return;
      }
      context.drawImage(image, 0, 0, width, height);
      canvas.toBlob((blob) => {
        URL.revokeObjectURL(svgUrl);
        if (!blob) return;
        const pngUrl = URL.createObjectURL(blob);
        const link = document.createElement("a");
        link.href = pngUrl;
        link.download = `crime-taxonomy-atlas-${new Date().toISOString().slice(0, 10)}.png`;
        link.click();
        URL.revokeObjectURL(pngUrl);
      }, "image/png");
    };
    image.src = svgUrl;
  }

  const nodeMap = new Map(displayed.nodes.map((n) => [n.id, n]));
  const activeGraphNodeId = displayed.nodes.some((n) => n.id === focusedNodeId)
    ? focusedNodeId
    : displayed.nodes[0]?.id;
  const layoutSelection = (next: Layout) => {
    setLayout(next);
    setPan({ x: 0, y: 0 });
  };
  const canvasMouseDown = (e: React.MouseEvent<SVGSVGElement>) => {
    if (e.target === e.currentTarget)
      setDrag({ x: e.clientX, y: e.clientY, px: pan.x, py: pan.y });
  };
  const canvasMouseMove = (e: React.MouseEvent<SVGSVGElement>) => {
    if (drag)
      setPan({
        x: drag.px + e.clientX - drag.x,
        y: drag.py + e.clientY - drag.y,
      });
  };
  const canvasTouchStart = (event: React.TouchEvent<SVGSVGElement>) => {
    if (event.touches.length === 2) {
      const first = event.touches.item(0)!;
      const second = event.touches.item(1)!;
      pinchDistanceRef.current = Math.hypot(
        second.clientX - first.clientX,
        second.clientY - first.clientY,
      );
      setDrag(null);
    } else if (
      event.touches.length === 1 &&
      event.target === event.currentTarget
    ) {
      const touch = event.touches.item(0)!;
      setDrag({ x: touch.clientX, y: touch.clientY, px: pan.x, py: pan.y });
    }
  };
  const canvasTouchMove = (event: React.TouchEvent<SVGSVGElement>) => {
    if (event.touches.length !== 2) {
      pinchDistanceRef.current = null;
      const touch = event.touches.item(0);
      if (touch && drag) {
        setPan({
          x: drag.px + touch.clientX - drag.x,
          y: drag.py + touch.clientY - drag.y,
        });
      }
      return;
    }

    const first = event.touches.item(0)!;
    const second = event.touches.item(1)!;
    const distance = Math.hypot(
      second.clientX - first.clientX,
      second.clientY - first.clientY,
    );
    const previousDistance = pinchDistanceRef.current;
    if (previousDistance && previousDistance > 0) {
      setZoom((current) =>
        Math.min(2.4, Math.max(0.55, current * (distance / previousDistance))),
      );
    }
    pinchDistanceRef.current = distance;
  };
  const canvasTouchEnd = (event: React.TouchEvent<SVGSVGElement>) => {
    if (event.touches.length < 2) {
      pinchDistanceRef.current = null;
      setDrag(null);
    }
  };
  const canvasTouchCancel = () => {
    pinchDistanceRef.current = null;
    setDrag(null);
  };
  const openSelection = (node: Node) => {
    setSelected(node);
    setRightOpen(true);
  };
  const focusGraphNode = (node: Node) => {
    setFocusedNodeId(node.id);
    const elements =
      graphSvgRef.current?.querySelectorAll<SVGGElement>("[data-node-id]");
    [...(elements ?? [])]
      .find((element) => element.dataset.nodeId === node.id)
      ?.focus();
  };
  const handleGraphNodeKeyDown = (
    event: React.KeyboardEvent<SVGGElement>,
    node: Node,
  ) => {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      openSelection(node);
      return;
    }

    const directionalKey =
      event.key === "ArrowRight" ||
      event.key === "ArrowLeft" ||
      event.key === "ArrowUp" ||
      event.key === "ArrowDown";
    if (directionalKey) {
      event.preventDefault();
      const direction =
        event.key === "ArrowRight"
          ? "right"
          : event.key === "ArrowLeft"
            ? "left"
            : event.key === "ArrowUp"
              ? "up"
              : "down";
      const candidates = displayed.nodes
        .filter((candidate) => candidate.id !== node.id)
        .map((candidate) => {
          const dx = candidate.x - node.x;
          const dy = candidate.y - node.y;
          const forward =
            direction === "right"
              ? dx
              : direction === "left"
                ? -dx
                : direction === "down"
                  ? dy
                  : -dy;
          const perpendicular =
            direction === "right" || direction === "left"
              ? Math.abs(dy)
              : Math.abs(dx);
          return { candidate, forward, score: forward + perpendicular * 2 };
        })
        .filter((candidate) => candidate.forward > 0)
        .sort((a, b) => a.score - b.score);
      const next = candidates[0]?.candidate;
      if (next) focusGraphNode(next);
      return;
    }

    if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      const next =
        event.key === "Home"
          ? displayed.nodes[0]
          : displayed.nodes[displayed.nodes.length - 1];
      if (next) focusGraphNode(next);
    }
  };

  return (
    <main className="app">
      <div className="sr-only" aria-live="polite" aria-atomic="true">
        {selectionAnnouncement}
      </div>
      <header className="topbar">
        <button
          className="mobile-menu"
          aria-label={leftOpen ? "Close graph controls" : "Open graph controls"}
          aria-expanded={leftOpen}
          aria-controls="atlas-controls"
          onClick={() => setLeftOpen(!leftOpen)}
        >
          <Menu size={17} />
        </button>
        <div className="brand">
          <div className="brandmark" />
          <div>
            <strong>Crime Taxonomy</strong>
            <small>Classification atlas</small>
          </div>
        </div>
        <nav className="nav" aria-label="Primary navigation">
          <Link className="active" href="/">
            Atlas
          </Link>
          <Link href="/explore">Explore</Link>
          <Link href="/crosswalk">Crosswalk</Link>
          <Link href="/ambiguities">Ambiguity</Link>
        </nav>
        <div className="top-actions">
          <span className="source-badge">● &nbsp; PUBLIC SOURCE DATA</span>
          <div className="searchbox">
            <Search size={13} />
            <input
              id="atlas-search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search classifications"
              aria-label="Search classifications"
            />
            <span className="kbd">⌘K</span>
          </div>
        </div>
      </header>
      <section className="workspace">
        <aside
          id="atlas-controls"
          className={`side left ${leftOpen ? "open" : ""}`}
        >
          <p className="section-label">Atlas controls</p>
          <div className="control-group">
            <div className="control-title">
              Layout <span className="tiny">{layout}</span>
            </div>
            {layoutOptions.map((item, i) => (
              <button
                key={item}
                className={`option ${layout === item ? "selected" : ""}`}
                onClick={() => layoutSelection(item)}
              >
                <span
                  className="dot"
                  style={{
                    background: layout === item ? "var(--lime)" : "#555d68",
                  }}
                />
                {item}
              </button>
            ))}
          </div>
          <div className="control-group">
            <div className="control-title">Classification family</div>
            <select
              aria-label="Classification family"
              value={familyFilter}
              onChange={(e) => setFamilyFilter(e.target.value)}
              style={{
                width: "100%",
                background: "#171a20",
                color: "#bac0c9",
                border: "1px solid #30343d",
                borderRadius: 3,
                padding: "7px 6px",
                fontSize: 10,
              }}
            >
              <option>All families</option>
              {families.map((f) => (
                <option key={f}>{f}</option>
              ))}
            </select>
          </div>
          <div className="control-group">
            <div className="control-title">Display</div>
            <label className="checkrow">
              <input
                type="checkbox"
                checked={activeOnly}
                onChange={(e) => setActiveOnly(e.target.checked)}
              />{" "}
              Active IUCR codes
            </label>
            <label className="checkrow">
              <input
                type="checkbox"
                checked={mappedOnly}
                onChange={(e) => setMappedOnly(e.target.checked)}
              />{" "}
              With observations only
            </label>
            <label className="checkrow">
              <input
                type="checkbox"
                checked={showHierarchy}
                onChange={(e) => setShowHierarchy(e.target.checked)}
              />{" "}
              Catalog hierarchy
            </label>
            <label className="checkrow">
              <input
                type="checkbox"
                checked={showObserved}
                onChange={(e) => setShowObserved(e.target.checked)}
              />{" "}
              Observed associations
            </label>
          </div>
          <div className="control-group">
            <div className="control-title">
              Label density <span className="tiny">{labelDensity}%</span>
            </div>
            <input
              className="range"
              type="range"
              min="0"
              max="100"
              value={labelDensity}
              aria-label="Label density"
              aria-valuetext={`${labelDensity} percent`}
              onChange={(e) => setLabelDensity(+e.target.value)}
            />
            <div className="range-labels">
              <span>Less</span>
              <span>More</span>
            </div>
          </div>
          <button className="option" onClick={exportData}>
            <Download size={13} /> Export graph JSON
          </button>
        </aside>
        <section
          className="graph-stage"
          aria-label="Interactive classification graph"
        >
          <div className="graph-head">
            <div className="eyebrow">Classification universe · Chicago</div>
            <h1 className="graph-title">The classification atlas</h1>
            <div className="graph-sub">
              Explore {catalog.length || "…"} IUCR codes and observed links to
              Chicago-published FBI codes.
            </div>
          </div>
          {catalog.length === 0 ? (
            <div className="no-data">Loading official source snapshot…</div>
          ) : null}
          <svg
            ref={graphSvgRef}
            className="graph-canvas"
            viewBox="0 0 1040 700"
            role="group"
            aria-label="Interactive graph of Chicago IUCR classifications and observed Chicago-published FBI code associations"
            aria-describedby="graph-keyboard-instructions"
            onMouseDown={canvasMouseDown}
            onMouseMove={canvasMouseMove}
            onMouseUp={() => setDrag(null)}
            onMouseLeave={() => setDrag(null)}
            onTouchStart={canvasTouchStart}
            onTouchMove={canvasTouchMove}
            onTouchEnd={canvasTouchEnd}
            onTouchCancel={canvasTouchCancel}
            onWheel={(e) => {
              e.preventDefault();
              setZoom((z) =>
                Math.min(2.4, Math.max(0.55, z * (e.deltaY < 0 ? 1.08 : 0.92))),
              );
            }}
            style={{ touchAction: "none" }}
          >
            <desc id="graph-keyboard-instructions">
              Use the arrow keys to move focus to the nearest graph node in that
              direction. Home and End move to the first and last visible nodes.
              Press Enter or Space to inspect a node.
            </desc>
            <g
              transform={`translate(${pan.x} ${pan.y}) translate(520 350) scale(${zoom}) translate(-520 -350)`}
            >
              {displayed.links.map((l, i) => {
                const a = nodeMap.get(l.source),
                  b = nodeMap.get(l.target);
                if (!a || !b) return null;
                const isObserved = l.kind === "observed";
                const active =
                  selected && (selected.id === a.id || selected.id === b.id);
                return (
                  <path
                    key={`${l.source}-${l.target}-${i}`}
                    d={`M${a.x},${a.y} Q${(a.x + b.x) / 2},${(a.y + b.y) / 2 + (isObserved ? -14 : 5)} ${b.x},${b.y}`}
                    fill="none"
                    stroke={isObserved ? "#54e3da" : "#535b66"}
                    strokeWidth={active ? 1.5 : isObserved ? 0.8 : 0.55}
                    strokeDasharray={isObserved ? "3 4" : undefined}
                    opacity={
                      selected
                        ? active
                          ? 0.78
                          : 0.055
                        : isObserved
                          ? 0.18
                          : 0.24
                    }
                  />
                );
              })}
              {displayed.nodes.map((n) => {
                const isSelected = selected?.id === n.id;
                const isFamily = n.kind === "family",
                  isFbi = n.kind === "chicago_fbi";
                const size = isFamily ? 5.8 : isFbi ? 4.6 : 2.7;
                const near =
                  selected &&
                  (selected.id === n.id ||
                    displayed.links.some(
                      (l) =>
                        (l.source === selected.id && l.target === n.id) ||
                        (l.target === selected.id && l.source === n.id),
                    ));
                const match =
                  query.trim() &&
                  `${n.label} ${n.record?.secondary_description ?? ""}`
                    .toLowerCase()
                    .includes(query.toLowerCase());
                const showLabel =
                  isFamily ||
                  isFbi ||
                  isSelected ||
                  match ||
                  (labelDensity > 60 &&
                    n.kind === "iucr" &&
                    parseInt(n.label.slice(-1), 10) === 0);
                return (
                  <g
                    key={n.id}
                    data-node-id={n.id}
                    onFocus={() => setFocusedNodeId(n.id)}
                    onClick={(e) => {
                      e.stopPropagation();
                      openSelection(n);
                    }}
                    onDoubleClick={(e) => {
                      e.stopPropagation();
                      setSelected(n);
                      setPan({ x: 520 - n.x, y: 350 - n.y });
                      setZoom(1.5);
                    }}
                    tabIndex={activeGraphNodeId === n.id ? 0 : -1}
                    role="button"
                    aria-label={`${n.kind === `iucr` ? `IUCR ${n.label}: ${n.record?.secondary_description}` : n.label}`}
                    onKeyDown={(e) => handleGraphNodeKeyDown(e, n)}
                    style={{
                      cursor: "pointer",
                      opacity: selected
                        ? near
                          ? 1
                          : 0.2
                        : query
                          ? showLabel
                            ? 1
                            : 0.24
                          : 1,
                    }}
                  >
                    {isSelected && (
                      <circle
                        cx={n.x}
                        cy={n.y}
                        r={size + 6}
                        fill="none"
                        stroke="#c4f96b"
                        strokeWidth="1"
                        opacity=".8"
                      />
                    )}
                    <circle
                      cx={n.x}
                      cy={n.y}
                      r={size}
                      fill={
                        n.kind === "iucr" && !n.record?.active
                          ? "#171a20"
                          : n.color
                      }
                      stroke={
                        n.kind === "chicago_fbi"
                          ? "#54e3da"
                          : n.kind === "iucr" && !n.record?.active
                            ? "#65707c"
                            : n.color
                      }
                      strokeWidth={isFamily ? 1.3 : 1}
                      opacity={isFamily ? 0.95 : isFbi ? 0.78 : 0.88}
                    />
                    {showLabel && (
                      <text
                        x={n.x + (isFamily ? 10 : 8)}
                        y={n.y + 3}
                        fill={
                          isSelected
                            ? "#f0f2f5"
                            : isFamily
                              ? "#d5d9df"
                              : isFbi
                                ? "#9da6b2"
                                : "#aeb5be"
                        }
                        fontSize={isFamily ? 9 : isFbi ? 8 : 7}
                        fontFamily={n.kind === "iucr" ? "monospace" : "Arial"}
                      >
                        {isFamily
                          ? n.label
                          : n.kind === "iucr"
                            ? `${n.label}  ${n.record?.secondary_description}`
                            : `${n.label} · Chicago FBI`}
                      </text>
                    )}
                  </g>
                );
              })}
            </g>
          </svg>
          {tableOpen && (
            <div className="atlas-table-overlay">
              <div className="table-heading">
                <div>
                  <div className="eyebrow">Accessible classification list</div>
                  <div className="table-sub">
                    Current Chicago IUCR catalog ·{" "}
                    {displayed.nodes.filter((n) => n.kind === "iucr").length}{" "}
                    shown
                  </div>
                </div>
                <button
                  className="close-button"
                  aria-label="Close classification table"
                  onClick={() => setTableOpen(false)}
                >
                  <X size={16} />
                </button>
              </div>
              <table>
                <thead>
                  <tr>
                    <th scope="col">IUCR</th>
                    <th scope="col">Primary description</th>
                    <th scope="col">Secondary description</th>
                    <th scope="col">Index</th>
                    <th scope="col">Status</th>
                  </tr>
                </thead>
                <tbody>
                  {displayed.nodes
                    .filter((n) => n.kind === "iucr")
                    .map((n) => (
                      <tr key={n.id} onClick={() => openSelection(n)}>
                        <td className="mono">
                          <button
                            className="table-code-button"
                            aria-label={`Inspect IUCR ${n.label}: ${n.record?.secondary_description}`}
                            onClick={(e) => {
                              e.stopPropagation();
                              openSelection(n);
                            }}
                          >
                            {n.label}
                          </button>
                        </td>
                        <td>{n.record?.primary_description}</td>
                        <td>{n.record?.secondary_description}</td>
                        <td>{n.record?.index_code}</td>
                        <td>{n.record?.active ? "Active" : "Inactive"}</td>
                      </tr>
                    ))}
                </tbody>
              </table>
            </div>
          )}
          <div
            className="graph-legend"
            role="group"
            aria-label="Graph node and relationship legend"
          >
            <span className="legend-item">
              <span
                className="swatch"
                style={{ background: "var(--lime)" }}
                aria-hidden="true"
              />{" "}
              IUCR code
            </span>
            <span className="legend-item">
              <span
                className="swatch"
                style={{ background: "var(--cyan)" }}
                aria-hidden="true"
              />{" "}
              Chicago FBI field
            </span>
            <span className="legend-item">
              <span className="legend-line" aria-hidden="true" /> Catalog family
            </span>
            <span className="legend-item">
              <span className="legend-dash" aria-hidden="true" /> Observed in
              records
            </span>
          </div>
          <div className="graph-tools">
            <button
              className="toolbtn"
              title="Zoom in"
              aria-label="Zoom in"
              onClick={() => setZoom((z) => Math.min(2.4, z * 1.15))}
            >
              <Plus size={15} />
            </button>
            <button
              className="toolbtn"
              title="Zoom out"
              aria-label="Zoom out"
              onClick={() => setZoom((z) => Math.max(0.55, z / 1.15))}
            >
              <Minus size={15} />
            </button>
            <button
              className="toolbtn"
              title="Fit graph"
              aria-label="Fit graph"
              onClick={() => {
                setZoom(0.86);
                setPan({ x: 0, y: 0 });
              }}
            >
              <Crosshair size={14} />
            </button>
            <button
              ref={tableToggleRef}
              className={`toolbtn ${tableOpen ? "on" : ""}`}
              title="Browse classifications as a table"
              aria-label="Browse classifications as a table"
              aria-pressed={tableOpen}
              onClick={() => setTableOpen(!tableOpen)}
            >
              <List size={14} />
            </button>
            <button
              className="toolbtn"
              title="Export graph as GraphML"
              aria-label="Export graph as GraphML"
              onClick={exportGraphMl}
            >
              <Download size={14} />
            </button>
            <button
              className="toolbtn"
              title="Export graph as SVG"
              aria-label="Export graph as SVG"
              onClick={exportSvg}
            >
              <Download size={14} />
            </button>
            <button
              className="toolbtn"
              title="Export graph as PNG"
              aria-label="Export graph as PNG"
              onClick={exportPng}
            >
              <Download size={14} />
            </button>
            <button
              className="toolbtn"
              title="Export graph as JSON"
              aria-label="Export graph as JSON"
              onClick={exportData}
            >
              <Download size={14} />
            </button>
            <button
              className="toolbtn"
              title="Show selection details"
              aria-label="Show selection details"
              onClick={() => setRightOpen(!rightOpen)}
            >
              <Layers3 size={14} />
            </button>
          </div>
        </section>
        <aside
          id="classification-inspector"
          aria-label="Classification inspector"
          className={`side right ${rightOpen ? "open" : ""}`}
        >
          <div className="selection-header">
            <p className="section-label" style={{ margin: 0 }}>
              Classification inspector
            </p>
            <button
              className="close-button"
              aria-label="Close inspector"
              onClick={() => {
                setRightOpen(false);
                setSelected(null);
              }}
            >
              <X size={15} />
            </button>
          </div>
          {!selected ? (
            <div className="empty-inspector">
              <div className="empty-glyph">
                <Crosshair size={17} />
              </div>
              <h2>Select a classification</h2>
              <p>
                Choose any node to inspect its code, taxonomy placement and
                source evidence.
              </p>
            </div>
          ) : (
            <div style={{ paddingTop: 22 }}>
              <div className="node-kind">
                {selected.kind === "iucr"
                  ? "Chicago IUCR classification"
                  : selected.kind === "chicago_fbi"
                    ? "Chicago-published FBI field"
                    : "IUCR primary description"}
              </div>
              <div className="node-code" style={{ color: selected.color }}>
                {selected.kind === "family" ? "FAMILY" : selected.label}
              </div>
              <div className="node-label">
                {selected.kind === "iucr"
                  ? selected.record?.secondary_description
                  : selected.label}
              </div>
              {selected.kind === "iucr" && selected.record && (
                <>
                  <div className="meta-row">
                    <span>Primary description</span>
                    <b>{selected.record.primary_description}</b>
                  </div>
                  <div className="meta-row">
                    <span>Index classification</span>
                    <b>
                      {selected.record.index_code === "I"
                        ? "Index"
                        : "Non-index"}
                    </b>
                  </div>
                  <div className="meta-row">
                    <span>Catalog status</span>
                    <b>{selected.record.active ? "Active" : "Inactive"}</b>
                  </div>
                  <div className="meta-row">
                    <span>Observed records</span>
                    <b>{selectedObserved.toLocaleString()}</b>
                  </div>
                  <div className="meta-row">
                    <span>Associated code pairs</span>
                    <b>{selectedPairCount}</b>
                  </div>
                  <section aria-labelledby="observed-associations-title">
                    <p
                      className="section-label"
                      id="observed-associations-title"
                    >
                      Observed Chicago FBI field associations
                    </p>
                    {selectedAssociations.length > 0 ? (
                      <ul
                        className="association-list"
                        aria-label={`Observed associations for IUCR ${selected.label}`}
                      >
                        {selectedAssociations.map((item) => (
                          <li key={item.code}>
                            <span>
                              Observed co-occurrence with Chicago-published FBI
                              code <b>{item.code}</b>
                            </span>
                            <span>
                              {item.records.toLocaleString()} grouped records
                            </span>
                          </li>
                        ))}
                      </ul>
                    ) : (
                      <p className="association-empty">
                        No grouped source records with a usable
                        Chicago-published FBI field were observed for this IUCR
                        code.
                      </p>
                    )}
                    <p className="association-note">
                      These record associations describe co-occurrence; they do
                      not establish semantic equivalence between classification
                      systems.
                    </p>
                  </section>
                  <div className="evidence-box">
                    <b>Observed association</b>
                    <p>
                      Grouped counts from Chicago crime records share this IUCR
                      and a Chicago-published FBI code. This is empirical
                      co-occurrence, not a verified equivalence between
                      classification systems.
                    </p>
                  </div>
                </>
              )}
              {selected.kind === "chicago_fbi" && (
                <>
                  <div className="meta-row">
                    <span>Record count</span>
                    <b>{(selected.total ?? 0).toLocaleString()}</b>
                  </div>
                  <div className="evidence-box">
                    <b>Namespace note</b>
                    <p>
                      Chicago&apos;s published FBI field is kept separate from
                      FBI UCR/SRS and NIBRS. Code resemblance alone does not
                      establish matching definitions.
                    </p>
                  </div>
                </>
              )}
              {selected.kind === "family" && (
                <>
                  <div className="meta-row">
                    <span>IUCR codes</span>
                    <b>{selected.total}</b>
                  </div>
                  <div className="evidence-box">
                    <b>Catalog relationship</b>
                    <p>
                      IUCR records are grouped by the primary description
                      published in the current Chicago catalog.
                    </p>
                  </div>
                </>
              )}
              <a
                className="external"
                href="https://data.cityofchicago.org/d/c7ck-438e"
                target="_blank"
                rel="noreferrer"
              >
                View Chicago source ↗
              </a>
            </div>
          )}
        </aside>
      </section>
      <footer className="footer">
        <span>
          CLASSIFICATIONS <b>{catalog.length || "—"}</b>
        </span>
        <span>
          OBSERVED GROUPS <b>{observations.length || "—"}</b>
        </span>
        <span>
          FBI CODE VALUES{" "}
          <b>{new Set(observations.map((o) => o.fbi_code)).size || "—"}</b>
        </span>
        <span className="right-note">
          Source snapshot ·{" "}
          {sourceDate
            ? new Date(sourceDate).toLocaleDateString("en-US", {
                year: "numeric",
                month: "short",
                day: "numeric",
              })
            : "loading"}
        </span>
        <CityDisclaimer />
      </footer>
    </main>
  );
}
