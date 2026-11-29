## Contributing

Contributions to Crime Taxonomy are welcome. Before starting a substantial change, open an issue in the [GitHub repository](https://github.com/ranajahanzaib/crime-taxonomy) to discuss its scope.

### Development setup

Install the prerequisites listed in the README, then run:

```sh
git clone https://github.com/ranajahanzaib/crime-taxonomy.git
cd crime-taxonomy
cp .env.example .env
make setup
make ingest
make dev
```

Run the checks relevant to a change before opening a pull request:

```sh
make test
make lint
corepack pnpm --filter @crime-taxonomy/web typecheck
corepack pnpm --filter @crime-taxonomy/web build
```

### Contribution guidelines

- Follow the existing language and formatting conventions for Rust, Python, TypeScript, and SQL.
- Add or update tests for changed behavior.
- Update the README when setup, supported behavior, or data limitations change.
- Preserve source codes, release identifiers, retrieval provenance, and publisher terminology.
- Keep source-record associations separate from semantic equivalence claims. Do not add a crosswalk without cited evidence and a documented review state.
- Do not commit credentials, local environment files, individual crime records, or unreviewed generated snapshots.

Open a pull request against `main` with a concise summary, relevant issue link, and the checks run. Use the pull request template to describe behavior changes and compatibility impact.
