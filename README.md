# forklore

Scrape, store, and serve the **ETHGlobal Showcase project database** — every
project from completed hackathons (~20,200 projects across 81 events,
2019–2026) — as a fast, queryable dataset for hackathon participants, plus an
installable agent skill for researching past hackathons.

**Live:** [forklore.skyguy.dev](https://forklore.skyguy.dev) · dataset at
[forklore-data.skyguy.dev/latest](https://forklore-data.skyguy.dev/latest/)
(GitHub mirror: [5kyguy.github.io/forklore](https://5kyguy.github.io/forklore/))

Formerly `ethshowcase` — GitHub redirects the old repo and release-asset URLs
(clone, browse, `latest/download/*` all keep working). The old Pages URL
(`5kyguy.github.io/ethshowcase/`) does **not** redirect — everything published
(skill, README, releases) points at the new URL.

Built in Rust: legacy hackathons parse the RSC flight payload; newer pages use
compact listing cards plus HTML detail parsing. No browser automation.

## How it works

ETHGlobal's showcase is a Next.js app. Older events embedded full project
records in the RSC flight stream; newer listings ship compact cards
(`?events=<slug>&page=N`), with long-form fields on HTML project pages. So:

1. `index` — walk `/showcase?page=N` until it stops yielding projects (legacy
   full index; fails safe if page 1 is empty on the new layout).
2. `update --events mumbai,agenticmarkets` — incremental per-event scrape +
   merge into an existing snapshot (preferred for new hackathons).
3. `details` — fetch project pages for description / how-it's-made (legacy).
4. `build` — persist to SQLite with FTS5 full-text search, and/or emit a
   zero-dependency static search site.
5. `serve` — queryable HTTP API over the database.

Every raw HTML response is cached gzipped on disk, so re-parses and interrupted
runs never re-hit ETHGlobal. Requests are paced (default ~3 req/s ceiling,
2 concurrent), retried with exponential backoff, and the client adapts
automatically to rate limiting: each 429 doubles the global request spacing
and starts a shared quiet period (15 s doubling up to 5 min); sustained
success slowly recovers pace. Identifying User-Agent — be a good citizen.

## Install / build

```sh
cargo build --release
# binary: target/release/forklore
```

## Usage

```sh
# 1. Full index (cached; ~440 requests)
forklore index

# 2. Detail pages for description/how-it's-made (~10-20 min, resumable)
forklore details

# 3. Build SQLite (FTS5) + static site (past hackathons only by default)
forklore build --site site/dist

# 3b. Keep live/current-event data instead (not recommended for the
# published dataset — the current hackathon's tracks and prizes churn)
forklore build --site site/dist --include-live

# 4. Query API on :8080
forklore serve
```

> **Past-only builds.** `build` keeps only events that finished before the
> build time: cancelled events and the currently-running hackathon's tracks
> (whose slugs appear only on project pages) are excluded and stale rows are
> pruned. The applied rule is recorded in `stats.json` → `cutoff`, and
> `as_of` carries the data snapshot date.
>
> **Note on `finalist`:** ETHGlobal's showcase has no finalist badge; the flag
> marks ranked placement winners (1st/2nd/3rd place in any track, or
> finalist/winner placements). 1,910 of 19,002 past-only projects qualify. Use
> the `prize=` filter for sponsor-specific and pool-prize queries.

### API

```text
GET /api/projects?q=uniswap&event=ethonline2025&year=2025&finalist=true&prize=1st&limit=50&offset=0
GET /api/projects/:id            # id or "slug-id"
GET /api/events
GET /api/stats
GET /healthz
```

### Static site

`site/dist` is a fully static, zero-dependency search UI (client-side search
over titles/taglines/summaries, event/year/finalist filters, per-project detail
views). Drop it on GitHub Pages, Cloudflare Pages, or any static host.

### Agent skill

`.agents/skills/forklore/` packages the dataset as an agent skill (SKILL.md and tested query recipes): any OpenCode / Claude Code / Codex session can then
answer "what won at HackFS 2023?", "has X been built before?", or trend
questions from this dataset — past hackathons only.

Run the [installer](scripts/install.sh) **inside your hackathon project**. It uses `npx` to install the agent skill, not the Rust CLI or the dataset.

```bash
curl -fsSL https://skyguy.dev/forklore/install | bash
```

Or use the [skills CLI](https://github.com/vercel-labs/skills) directly on any platform:

```sh
npx skills add 5kyguy/forklore
# later: npx skills update forklore
```

No Node? Plain git works everywhere:

```sh
git clone --depth 1 https://github.com/5kyguy/forklore /tmp/forklore
mkdir -p ~/.config/opencode/skills
cp -r /tmp/forklore/.agents/skills/forklore ~/.config/opencode/skills/
```

The skill works with zero local setup (hosted JSON + `jq`), the
[SQLite dataset](https://forklore-data.skyguy.dev/latest/) (FTS5), or a
local `forklore serve` instance — see `.agents/skills/forklore/references/`.

### Debugging the parser

```sh
forklore inspect saved-page.html          # table of extracted projects
forklore inspect --json saved-page.html   # full resolved records
```

## CLI reference

| Command | Purpose |
| --- | --- |
| `index` | Walk listing pages → `data/projects.index.jsonl` + `data/events.json` |
| `update` | Scrape specific finished events (`--events`) and merge into `projects.jsonl` |
| `details` | Fetch project pages, merge descriptions → `data/projects.jsonl` |
| `build` | JSONL → SQLite (FTS5), optionally `--site <dir>`; past-only by default, `--include-live` keeps current-event data |
| `serve` | HTTP API over the built DB |
| `stats` | Dataset statistics |
| `inspect` | Parse a saved HTML file (fixture debugging) |

Common flags: `--concurrency` (default 2), `--interval-ms` (default 350,
adaptive slowdown applies on top), `--force` (refetch details), `--fresh`
(bypass raw-HTML cache), `--max-pages` (test runs).

## Ethics & legality notes

- Scrapes only **publicly accessible** pages, at a polite, paced rate with an
  identifying User-Agent.
- Every dataset record keeps a `showcase_url` linking back to the original
  ETHGlobal page; project content belongs to its authors.
- The raw-HTML cache keeps load on ETHGlobal minimal — re-runs after parser
  fixes never re-download.
- Intended for hackathon community/mentoring use. Don't resell the data.

## License

MIT

## Hosting

```sh
forklore build --site site/dist
scripts/deploy-site.sh          # pushes gh-pages + dispatches the Actions deploy
scripts/release-dataset.sh v2026.13   # dataset snapshot as a GH release
# Cloudflare mirror (once CLOUDFLARE_* secrets are set — see below):
scripts/deploy-data.sh v2026.13  # → R2, served at forklore-data.skyguy.dev
```

GitHub Pages deploys via the `deploy-site` workflow (artifact-based; the
legacy branch builder proved unreliable for the ~19k-file tree). The API
(`forklore serve`) is a single static binary — deploy it anywhere (Fly.io,
a VPS, or Tailscale-only during the event) with the `forklore.db` file.

### Hosting: canonical Cloudflare, GitHub mirror

- **`forklore.skyguy.dev`** (Cloudflare Pages) — canonical search UI + Tier-1
  JSON (`stats.json`, `search.json`, `events.json`). Per-project detail JSON
  lives on R2 (Pages redirects `/data/p/*` there; the GitHub mirror still
  ships `data/p/` inline).
- **`forklore-data.skyguy.dev`** (R2) — canonical dataset downloads
  (`latest/forklore.db`, `p/{id}.json`, …; `releases/vX.Y/` immutable)
- `5kyguy.github.io/forklore` + GitHub Releases — automatic mirror/fallback
  (site deploys and releases push to both)

Both are wired through secret-gated jobs: every site deploy also pushes to CF
Pages (custom domain + DNS provisioned by the workflow), every release mirrors
to R2. One-time setup already done: R2 bucket `forklore` with the public
domain, Pages project `forklore` with `forklore.skyguy.dev` attached.
