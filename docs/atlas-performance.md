# Atlas performance benchmark

Run the isolated Chromium benchmark against the production build:

```sh
pnpm --filter @crime-taxonomy/web exec playwright install chromium
pnpm --filter @crime-taxonomy/web build
pnpm --filter @crime-taxonomy/web benchmark
```

The benchmark uses five fresh browser contexts at a 1440 × 900 viewport. It
waits until every catalog IUCR code is represented in the graph, then records
time from the first document script to graph readiness and from selecting the
Taxonomy tree layout to its selected label appearing. Each run also reports
catalog and graph sizes, browser version, host platform, logical processor
count, and device pixel ratio. CI runs this benchmark separately from the
browser smoke suite and prints a JSON record prefixed with `[atlas-benchmark]`.

## Local baseline

Measured on 2026-12-11 with Chromium 159.0.8154.6 on macOS arm64, 10 reported
logical processors, device pixel ratio 1, and the 1440 × 900 viewport:

| Measurement | Data size | Median | p95 |
| --- | ---: | ---: | ---: |
| Graph ready | 434 catalog codes; 493 graph nodes; 852 edges | 309.9 ms | 322.8 ms |
| Layout switch | Taxonomy tree layout | 271.4 ms | 271.8 ms |

The percentile uses nearest-rank on five samples, so p95 is the slowest sample
in this baseline. Results depend on the host, browser, and data snapshot; use
this record as a reproducible reference for comparable environments, not as a
cross-machine performance guarantee.
