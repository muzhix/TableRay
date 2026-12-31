<p align="center">
  <a href="README.zh-CN.md">中文</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="icon/TableRay.icon/Assets/TableRay-Dark.png">
    <img src="icon/TableRay.icon/Assets/TableRay-Light.png" width="96" alt="TableRay">
  </picture>
</p>

<h1 align="center">TableRay</h1>

<p align="center">
  <strong>A fast, elegant, native database client for macOS, powered by Rust.</strong><br>
  For backend and full-stack developers who maintain more than one environment.
</p>

<p align="center">
  <a href="https://github.com/muzhix/TableRay/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/muzhix/TableRay/ci.yml?branch=main&style=flat-square&label=ci"></a>
  &nbsp;
  <img alt="Status" src="https://img.shields.io/badge/status-pre--1.0-C9842A?style=flat-square">
  &nbsp;
  <img alt="Platform" src="https://img.shields.io/badge/platform-macOS%2015%2B%20Apple%20Silicon-3E4C59?style=flat-square">
  &nbsp;
  <img alt="Swift 6" src="https://img.shields.io/badge/swift-6-C9842A?style=flat-square&logo=swift&logoColor=white">
  &nbsp;
  <img alt="Rust 1.101.0" src="https://img.shields.io/badge/rust-1.101.0-3E4C59?style=flat-square&logo=rust&logoColor=white">
</p>

<p align="center">
  A product demo recording is not yet available in this repository.
</p>

TableRay is a native macOS database client for people who keep more than one environment online: development, staging, and production side by side. Connection profiles carry the environment identity for every browse, draft, comparison, and write. A headless Rust engine owns sessions, typed values, change plans, and receipts. The macOS shell stays keyboard-first and keeps the workspace bound to that identity.

The app starts offline and does not need a cloud account or a local daemon. Credentials stay in the macOS Keychain. Graphical edits stay in a local draft until you run an explicit commit that names the target environment. `⌘S` saves a local file or draft.

This repository is pre-1.0. Engineering work is currently in M4. There is no published GitHub Release yet. Most workspace labels currently ship in Simplified Chinese; brand strings include English and Simplified Chinese.

## What it does

- Manages connection profiles with environment tags and safety profiles, including TLS policy and SSH tunnel settings.
- Browses MySQL 8.4 and PostgreSQL 17 objects. PostgreSQL paths include the schema namespace.
- Runs SQL in an independent query session, with cancel, multi-result sets, and PostgreSQL aborted-transaction handling.
- Stages table edits locally, then reviews, conflict-checks, and commits them in a short transaction.
- Designs a single table’s structure, indexes, and properties, then applies the change in place after the matching risk check.
- Exports CSV or JSON, and imports CSV with a full-file precheck and fail-fast batches.
- Tracks background tasks and persisted verification items when a write result is unknown. Unknown commits are never replayed automatically.

The 1.0 baseline is MySQL 8.4 and PostgreSQL 17 on Apple Silicon macOS 15+. Cross-environment schema comparison and migration-script export are planned for M5. Signed `.dmg` distribution is planned for M6. Intel builds, Windows or Linux desktop clients, SQLite, Redis, and cross-dialect comparison are outside the 1.0 scope.

## Install

A public GitHub Release is not published yet. Tag `v0.1.0` exists, but it has no downloadable `TableRay-<version>-macOS.dmg` asset. Signed distribution is still planned for M6. Until then, build `TableRay.app` from this repository, or package a local disk image.

You need:

- macOS 15 or later on Apple Silicon (`arm64`)
- Xcode 16.2 or later (Xcode 26+ is preferred for the dual-appearance `.icon`)
- Rust 1.101.0, as pinned by `rust-toolchain.toml`
- `cargo-deny` 0.22.3 for `./scripts/check.sh`

```bash
git clone https://github.com/muzhix/TableRay.git
cd TableRay
./scripts/doctor.sh
./scripts/build-macos.sh --release
open apps/macos/build/DerivedData/Build/Products/Release/TableRay.app
```

To package a local disk image:

```bash
./scripts/package-dmg.sh
```

That writes `dist/TableRay-<version>-macOS.dmg`. Use `--unsigned` when no signing identity is available. `.github/workflows/release.yml` can publish the same unsigned DMG to a GitHub Release after a version tag is pushed, or after a manual run that names an existing tag. Developer ID signing and notarization remain an M6 gate. On first launch of an unsigned build, macOS may require right-click → Open.

`build-macos.sh` requires macOS and Xcode. For local signing, copy `apps/macos/TableRayShell/Config/LocalSigning.xcconfig.example` to `apps/macos/TableRayShell/Config/LocalSigning.xcconfig` and set your Team ID, or pass `--team <TEAM_ID>`. Use `--unsigned` when no signing identity is available.

See [scripts/README.md](scripts/README.md) for Debug, Beta, unsigned builds, DMG packaging, and the rest of the script entry points.

## Quick start

```bash
./scripts/dev-macos.sh
```

That command builds a Debug `TableRay.app` and opens it. Then:

1. On first launch, click **新建连接配置**. Credentials stay in the local Keychain.
2. Open the connection’s workspace window from the connection center.
3. Open a table from the object sidebar or with `⌘K`. Press `Space` to inspect the current row.
4. Press `⌘T` to open a SQL tab, then run the current statement or selection with `⌘Return`.
5. Edit a primary-key table in the grid. Changes stay in a local draft until you click **提交修改**, or **审查并提交** when the safety profile requires a second check.

`⌘S` saves a local SQL file or draft. It does not write to the database.

## Features

| Area | What you can do |
| --- | --- |
| Connections | Save profiles, environment tags, safety profiles, TLS policy, and SSH tunnel settings |
| Browse | Lazy object tree, stable-key paging, filters, sort, and on-demand full values |
| SQL | Independent query sessions, statement or selection run, cancel, and multi-result sets |
| Edit | Local drafts, undo, SQL preview, short-transaction commit, and three-way conflict review |
| Schema | Single-table structure, indexes, properties, create table, and in-place risk-gated apply |
| Transfer | CSV / JSON streaming export, CSV precheck import, and a shared task center |
| Safety | Unknown-commit verification items, object or database write gates, and a zero-leak menu bar |

Cross-environment schema comparison is not in this tree yet. The 1.0 comparison flow is export-only: it produces a migration script and a precheck list, and it does not apply changes to the other environment.

## Safety

- Every display, draft, comparison, and write plan binds a full object identity, including the PostgreSQL schema when it applies.
- Writes and conflict checks use original typed values. Formatted cell text is never turned back into SQL.
- Graphical edits stay local until an explicit commit that names the target environment. `Protected` profiles require a second confirmation.
- Preview and review do not hold a database write lock. The actual commit re-reads the loaded columns in a short transaction.
- If a write loses its acknowledgement, TableRay stores a verification item and never retries the commit on its own.
- Truncated or partial results stay labeled as incomplete. The menu bar never shows hosts, database names, SQL, or credentials.

## Development

```bash
./scripts/check.sh
./scripts/dev-macos.sh --watch
```

`check.sh` is the local and CI gate. On Linux it runs the Rust engine checks. Swift format, lint, and tests run on Apple Silicon macOS. `--watch` rebuilds and relaunches a Debug build after source changes.

Live MySQL 8.4.4 and PostgreSQL 17.2 tests use local Docker containers and `fixtures/` data only:

```bash
./scripts/dev-dbs.sh up
./scripts/test-dbs.sh
./scripts/dev-dbs.sh down
```

Details are in [scripts/README.md](scripts/README.md). Product rules live in [blueprint.md](blueprint.md). Domain terms live in [GLOSSARY.md](GLOSSARY.md).

## License

This repository does not currently publish a `LICENSE` file. The Rust workspace is marked `LicenseRef-Proprietary`. Third-party dependency licenses are listed in [docs/ops/third-party-licenses.md](docs/ops/third-party-licenses.md).
