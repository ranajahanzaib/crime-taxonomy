# Cloudflare Workers deployment

The public site is a static Next.js export. `apps/web/next.config.ts` writes the
export to `apps/web/out`, and `wrangler.jsonc` configures that directory as the
Worker's static assets. The deployed Worker serves the web application and its
checked-in data snapshots. It does not run the Rust API or PostgreSQL database.

## Prerequisites

- Node.js 22 or newer.
- Corepack with pnpm 10.26.2, as declared in the root `package.json`.
- A Cloudflare account with Workers access and Wrangler authentication.

Install the workspace dependencies and authenticate Wrangler:

```sh
corepack enable
pnpm install --frozen-lockfile
pnpm exec wrangler login
```

## Preview locally

Build the static export and serve it with Wrangler's local development server:

```sh
pnpm preview
```

The command runs the web production build and then `wrangler dev`. Open the local
URL printed by Wrangler and check the atlas, its data files, and the research
routes before deploying.

## Deploy

Build and deploy the Worker:

```sh
pnpm build
pnpm deploy
```

The Worker name and static asset directory come from `wrangler.jsonc`. Wrangler
prints the deployed URL when the upload completes. Open that URL and verify the
atlas and a research route load successfully.

For dashboard-managed Workers Builds, use the repository's root directory and
the matching build and deploy commands above. Keep the dashboard Worker name
equal to the `name` in `wrangler.jsonc`.

## Local full-stack development

The Docker Compose setup is separate from this static deployment. It runs
PostgreSQL, the Rust API, and the web application for local development:

```sh
cp .env.example .env
make dev
```

The static Worker deployment does not provision those services or connect to
their database. Do not treat a successful static deployment as verification of
the local API/database stack.
