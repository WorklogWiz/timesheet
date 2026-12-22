# Time Sheet

[![Rust](https://github.com/oyvindh/timesheet/actions/workflows/rust.yml/badge.svg)](https://github.com/oyvindh/timesheet/actions/workflows/rust.yml)
[![codecov](https://codecov.io/gh/oyvindh/timesheet/branch/main/graph/badge.svg)](https://codecov.io/gh/oyvindh/timesheet)

Rust project to manage Jira Work Logs from the command line.

Jira instance for testing: <https://norns.atlassian.net>

<!-- TOC -->
* [Time Sheet](#time-sheet)
  * [Directory structure](#directory-structure)
    * [Binaries](#binaries)
    * [Libraries](#libraries)
    * [Other stuff](#other-stuff)
  * [Sync model](#sync-model)
    * [Drafts and mirrors](#drafts-and-mirrors)
    * [Operations](#operations)
    * [CLI `timesheet sync` and `del`](#cli-timesheet-sync-and-del)
    * [Legacy schema migration](#legacy-schema-migration)
  * [Dependency graph](#dependency-graph)
  * [Maintainer notes](#maintainer-notes)
    * [Generate `pdf` from markdown files](#generate-pdf-from-markdown-files)
    * [Separating unit tests and integration tests](#separating-unit-tests-and-integration-tests)
      * [Integration tests execution](#integration-tests-execution)
  * [Installing the command line utility in your local environment](#installing-the-command-line-utility-in-your-local-environment)
  * [Cross-compiling to Windows on macOS](#cross-compiling-to-windows-on-macos)
  * [Commit messages and semantic versioning](#commit-messages-and-semantic-versioning)
<!-- TOC -->

## Directory structure

The project consists of the following modules:

### Binaries

* `cli/` - command line utility [`timesheet`](./cli/README.md) to register logged hours into Jira. There is a separate
           `README.md` file in the `cli/` directory, which explains how to use the command line utility.
* `tauri/` - desktop application: a Svelte frontend in `tauri/src/` and the Rust Tauri backend in
              `tauri/src-tauri/` (including the tray app and the sync panel).

### Libraries

* `jira` - Jira REST client (GET/POST/PUT/DELETE and worklog models)
* `worklog-core` - domain types, repository/tracker traits, and services (worklog, issue, user, Jira sync)
* `worklog-jira-adapter` - `IssueTrackerClient` implementation and conversions for Jira
* `worklog-sqlite-storage` - SQLite repositories and schema migrations
* `worklog-config` - configuration file and macOS Keychain credential handling
* `sync-integration-tests` - end-to-end sync scenarios against a mock Jira server

### Other stuff

* `docs/` - documentation and documentation assets

## Sync model

Jira is the source of truth. The local SQLite database is a **mirror plus
unsynced drafts**; there is no three-way merge, no conflict state, and no
tombstone table. The full flow is in [docs/sync-flow.png](docs/sync-flow.png)
(source: [docs/sync-flow.puml](docs/sync-flow.puml)).

### Drafts and mirrors

* **Draft** (`provider_worklog_id IS NULL`) — a local worklog that has not been
  created in Jira yet. Drafts are created by `timesheet add`, the timer, the
  desktop app, `--offline`, or local-only mode. They are freely editable and
  deletable locally.
* **Mirror** (`provider_worklog_id IS NOT NULL`) — a cached copy of a Jira
  worklog authored by the current user. Mirrors can always be rebuilt by
  refreshing from Jira.
* `tags` and `hidden_at` are local-only metadata and are never sent to Jira.
  Hidden rows stay in the database and can be restored locally; refresh never
  unhides them and never deletes or overwrites Jira worklogs.

### Operations

* **refresh** — read-only pull from Jira. It discovers issues from local keys
  plus recently worked Jira issues, fetches the current user's worklogs for
  the window (30 days by default), and upserts mirrors by
  `provider_worklog_id`, preserving local IDs, tags, and hidden state. Each
  issue's worklog fetch follows pagination until the reported `total` is
  covered; a short or empty page that claims more entries is treated as a
  fetch error rather than a complete result. A mirror is hidden locally only
  when its issue fetch succeeded, its `started_at` is inside the window, and
  the worklog is absent from that authoritative result. As a guard against an
  expired token, changed account, or missing permission, if every successful
  issue returns zero remote worklogs while in-window mirrors exist, refresh
  records a fetch error and skips hiding. Refresh never calls `POST`, `PUT`,
  or `DELETE` on Jira, and reports fetch errors instead of swallowing them. It
  also reports potential matches between drafts and remote worklogs.
* **refresh_all** — same read-only pull as refresh but with an all-time
  window (since the Unix epoch). In the desktop app, the single **Sync with
  Jira** button opens a range slider (30 days by default, up to All time) and
  an optional "Also upload local drafts" checkbox, so existing users can
  download their complete Jira worklog history.
* **push_drafts** — explicit, create-only upload of local drafts (`POST`).
  Drafts that are active, lack an issue key, or have a non-positive duration
  are skipped with a reason. A draft that potentially matches an existing
  Jira worklog (same issue, start within 15 minutes, duration within 10
  minutes) is not uploaded unless explicitly forced; if the duplicate check
  cannot run because the remote fetch failed, the draft is skipped. A failed
  upload leaves the draft unchanged and reports the error.
* **link_draft** — converts a draft into a mirror in place by adopting an
  existing Jira worklog's fields while keeping its local ID, tags, and hidden
  state. The desktop UI shows field differences and requires confirmation.
  No Jira write is performed.
* **edit_mirror** — write-through edit of a mirror. Changes are validated
  first; if the issue is unchanged, the Jira worklog is updated in place
  (`PUT`) and the local mirror only changes on success. If the issue changes,
  the new worklog is created first (`POST`) and the old one deleted afterwards;
  a failed delete is reported as a warning naming the orphaned worklog ID.
  Local-only edits (tags) never call Jira.
* **delete_mirror** — explicit delete with a scope. `LocalHide` only sets
  `hidden_at` and never calls Jira. `Jira` deletes the remote worklog first,
  then hides the local row; a typed not-found means it was already gone and is
  reported as a warning. Other failures leave the local row unchanged.

### CLI `timesheet sync` and `del`

`timesheet sync` runs refresh and then uploads local drafts. It never deletes
or overwrites Jira worklogs. Results and skipped drafts are printed to stdout;
fetch and upload errors are printed to stderr and make the command exit
non-zero. `--started <date>` sets the start of the refresh window (default:
last 30 days; minimum 1 day; rounded up to whole days so the requested start is
never dropped).

`timesheet del -i ISSUE -w WORKLOG_ID` explicitly deletes the worklog from Jira
and hides it locally. Add `--local-only` to hide it locally without touching
Jira. `timesheet add --offline` creates a draft without calling Jira; online
`add` attempts a create-only upload and leaves the draft in place if it fails.
Stopping a timer always saves a local draft; upload it explicitly with
`timesheet sync` (or the Sync dialog in the app).

### Legacy schema migration

Databases created by earlier versions (legacy schema v1 with separate
`worklog`, `timer`, `issue`, `component`, `issue_component`, and `user` tables)
are upgraded automatically to the current schema at storage initialization,
before any service or network access (schema v2 databases gain the
`hidden_reason` column):

* A consistent online backup file
  (`worklog.db.backup.YYYY-MM-DD_HH-MM-SS.mmm.db`) is created next to the
  database first.
* The migration runs in a single SQLite transaction; any failure rolls back
  and leaves the schema unchanged. It makes no Jira calls. If migration fails,
  the error reports the backup file path for recovery.
* Legacy `worklog` rows become mirrors. The provider ID uses the value of
  `jira_worklog_id` when that column exists and the value is non-empty
  (`COALESCE(NULLIF(jira_worklog_id, ''), id)`), falling back to the numeric
  `id`; rows with neither are skipped and logged rather than becoming drafts.
* Active legacy timers become active drafts; completed unsynced timers become
  stopped drafts; completed synced timers are skipped because their Jira
  worklog already migrated as a mirror (so nothing is re-uploaded as a
  duplicate).
* Issues and components become issues with component names as JSON tags;
  users are copied over.
* `schema_version` is set to 3. Databases with an unknown explicit version
  (dev-only intermediate builds) are rejected with an error asking you to
  delete the database.

## Dependency graph

Here is an overview of the dependencies, extracted from `Cargo.toml`
using: `cargo depgraph --workspace-only | dot -Tsvg -o docs/assets/deps.svg`

![Dependency graph](docs/assets/deps.svg)

## Maintainer notes

### Generate `pdf` from markdown files

`pandoc README.md -o README.pdf`

> To get `pandoc` on macOS use `brew install pandoc basictex`

### Separating unit tests and integration tests

Keeping unit tests separated from integration tests, the latter of which requires access to external services, is
crucial to maintain the code base.

Integration tests for any crate are located in the `tests/` directory.

#### Integration tests execution

*NOTE!* The following environment variables are required to execute the integration tests:

```shell
export JIRA_HOST=https://norns.atlassian.net
export JIRA_USER=your_jira_user@domain.name
export JIRA_TOKEN="ATATT3xFfGF0vIWdxrk1yqkbq5D4Q8EHp49NyxrWF-f6c89spnt..... . .-RIxM=9262A4F7"
```

To run only integration tests:

```sh
# Executes all tests embedded in the code structure of the library crates
cargo test --workspace --lib

# Executes all tests embedded in the code structure of the binary crates
# like for instance the cli and tui clients.
cargo test --workspace --bins

# Runs the integration tests in tests/ directory
cargo test --workspace --tests

# Runs all tests
cargo test --workspace --all-targets
```

## Installing the command line utility in your local environment

To install the command line utility in your local environment, run:

```shell
cargo install --path cli
```

## Cross-compiling to Windows on macOS

How to perform cross-compilation from Mac to Windows:

```shell
brew install mingw-w64
rustup target add x86_64-pc-windows-gnu
cargo build --target x86_64-pc-windows-gnu
```

This will install the `timesheet` executable in `$HOME/.cargo/bin`

**Note** This was the first entry I found on Google in June 2023. The Windows executable
is rather large, so perhaps there is a better way to do this.

## Commit messages and semantic versioning

We follow these guidelines <https://www.conventionalcommits.org/en/v1.0.0/#summary>
