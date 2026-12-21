# fits-header

A pure-Rust FITS header reader/writer: parse all cards from a FITS file, CRUD single or multiple header keywords, and serialize back to a valid FITS object.

## Agent Guidance

- **Keep dependencies minimal and pure-Rust.** The crate is MSVC-safe and publishable:
  **no C or system libraries**. Approved deps: `time` (dates), `thiserror` (errors),
  `skymath` (shared `DATE-OBS` parse/format, extracted from this crate), `serde`
  (optional, off-by-default feature), `proptest` (dev). Add a new dep only when it
  pays for itself and stays pure-Rust; prefer the standard library otherwise.
- **No app domain types.** `fits-header` exposes a generic `(keyword, value, comment)`
  header only. Application-specific mapping (e.g. `RawFileMetadata`) belongs in the
  consuming adapter, not here.
- **Round-trip is the contract.** `Header::parse(header.to_header_bytes())` must reproduce
  the header for representative inputs. Cards are exactly 80 bytes; headers pad to a
  2880-byte multiple. Add a round-trip test with every serialization change.
- **Header-scoped, not data-owning.** This crate never fabricates pixel data. Creating a
  file means appending caller-owned bytes after `to_header_bytes()`; editing a file means
  `Header::update_file`, which preserves the existing data unit byte-for-byte.
- **No AI attribution in commits.** A pre-commit `git commit` guard enforces this.

## AGENTS Layering

- This root `AGENTS.md` applies to the whole repository unless a deeper file overrides it.
- Put repo-wide workflow, architecture, tool, and source-of-truth guidance here.
- Add nested `AGENTS.md` files only for subtrees that need materially different rules.
- Prefer subtree placement over invented path metadata.

## Codex Project Settings

- Project and subfolder Codex overrides live in `.codex/config.toml`.
- MCP servers for this repo or subtree should be declared under `mcp_servers.<name>` in `.codex/config.toml`.
- Keep repo-specific Codex settings here and leave user-global defaults in `~/.codex/config.toml`.

## Architecture

<!-- BEGIN ps:architecture -->
Single library crate. The public surface lives in `src/lib.rs`:

- `Header` — an ordered `Vec` of cards `{ keyword, value, comment }` with a generic
  `get::<T>(keyword)` accessor over a `FromCard` trait (`String`/`f64`/`i64`/`u32`/`bool`
  and a `time` datetime), plus named wrappers (`get_str`/`get_f64`/…) and a setter/builder
  so arbitrary keywords can be written (vendor escape hatch). Supports CRUD over single or
  multiple keywords.
- `Header::parse(&[u8]) -> Result<Header>` — reads 2880-byte blocks / 80-byte cards, stops
  at `END`; retains HIERARCH, COMMENT, HISTORY, and unknown cards; decodes addressable
  HIERARCH values while preserving their original bytes until edited.
  `Header::read_from_file(path)` does the same from disk.
- `Header::to_header_bytes() -> Vec<u8>` — serializes cards back to a header block (`END`,
  2880 padding); the caller appends their own data to create a file.
- `Header::update_file(path, edit)` — edits an existing file's header in place, atomically,
  preserving the data unit (and any later HDUs) byte-for-byte.
- Helpers: sexagesimal parse (`sexagesimal_ra_to_deg`, `sexagesimal_dec_to_deg`) and
  format (`deg_to_sexagesimal_ra`/`_dec`), lenient numeric parsing, and MJD <-> calendar
  date conversion (via `time`). An optional `serde` feature adds Serialize/Deserialize.

See the specification under `specs/` for the detailed requirements.
<!-- END ps:architecture -->

## Path Mapping

| Path | Contents |
|------|----------|
| `docs/` | Documentation — `architecture/`, `decisions/` (ADRs), `api/`, `research/`, `runbooks/`, `product/`, `engineering/`, `operations/` |
| `specs/` | Feature specifications (speckit) |
| `infrastructure/` | Infrastructure config — `environments/` and `terraform/{modules,stacks,environments}/` |
| `tests/` | Integration and E2E tests |
| `scripts/` | Build tooling, automation |
| `assets/` | Static files |
| `archive/` | Retired / archived material |

## Build & Run

Library crate — no binary. Use the `Taskfile.yml`:

- `task build` — `cargo build`
- `task test` — `cargo test`
- `task lint` — `cargo clippy --all-targets --all-features -- -D warnings`
- `task fmt` / `task fmt-check` — format / check formatting
- `task verify` — fmt-check + lint + test (the local gate)
- `task doc` — build API docs

## Repo

- **GitHub**: nightwatch-astro/fits-header
- **Branch strategy**: feature branches off main, squash merge
