# Changelog

This is a changelog of the `dix` repository. It follows the
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format and adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Added

- `dix diff` and `dix last` take `-d`/`--direct` to only show packages that
  are, were or became direct, hiding changes to their dependencies.
  `DiffReport::retain_direct` does the same in the library.

### Changed

- Direct packages are no longer limited to NixOS systems. For a NixOS system
  or home-manager generation they are the packages it installs, and for any
  other path its direct dependencies.
- **Breaking:** Replaced `PackageDiff::selection` and its
  `DerivationSelectionStatus` with `PackageDiff::direct`, a `Direct` holding
  whether the package is direct on the `old` and `new` side. The JSON output's
  `selection` field is now `"direct": {"old": …, "new": …}`.
- **Breaking:** Renamed `StoreSnapshot::selected` to `StoreSnapshot::direct`.
- Snapshots are written in format version 2, which renames `selected` to
  `direct`. Version 1 snapshots are still read, with their `selected` packages
  as the direct ones.

## 3.0.0

### Added

- The `CHANGED`, `ADDED` and `REMOVED` headings now show how many packages
  they contain, e.g. `CHANGED (12)`.
- Each package in the JSON output has a `kind` field that is `version`,
  `amount` or `size`, depending on the most significant change it went
  through. `ChangeKind` and `PackageDiff::kind` expose the same in the library.
- Added the `dix last [N]` subcommand, which shows the changes leading up to
  the current profile generation, `dix last --all` for every generation, and
  `dix last --from A --to B` for the generations numbered A to B.
- Added the `dix snapshot <PATH>` subcommand, which prints the closure of a
  store path as a versioned JSON `SnapshotDocument`. This lets the closure be
  captured on one machine (e.g. a remote deployment target) and diffed on
  another.
- `StorePath`, `StorePathInfo` and `StoreSnapshot` now implement
  `Serialize`/`Deserialize`. `SnapshotDocument` serializes with the current
  format version, and `SnapshotDocument::from_json` rejects unknown format
  versions before parsing anything else.
- `dix diff` accepts JSON files written by `dix snapshot` in place of either
  store path.
- `Size`, used in reports and snapshots, is re-exported from the crate root.
- Added the default `cli` and `store` features. Library users that only diff
  snapshots can disable default features to drop the SQLite and command-line
  dependencies. `Store` requires `store`.
- `dix diff` and `dix last` take `--exit-code` to exit with 1 if the compared
  closures differ. `-q`/`--quiet` does the same without printing the diff.
  `DiffReport::has_changes` exposes the same check in the library.

### Fixed

- Versions with a suffix other than a pre-release marker (`alpha`, `beta`,
  `pre`, `rc`) now sort above their base version, so updating from `7.1.0` to
  `7.1.0-unstable-2026-01-25` is an upgrade instead of a downgrade.
- Numbers inside version components compare by value and letters ignore case,
  so `1.0-rc10` is newer than `1.0-rc9`, and `1.0-RC1` newer than
  `1.0-alpha`.
- Querying a path that is not a valid store path, e.g. one that exists on disk
  but was never registered, now fails instead of producing an empty closure.

### Changed

- **Breaking:** Diffing moved into the `diff` subcommand, so `dix <OLD> <NEW>`
  is now `dix diff <OLD> <NEW>`. Its options, like `--output`, belong to
  `diff`.
- **Breaking:** Removed `--force-correctness`; its behaviour is now the only
  one. dix never opens the Nix database with `?immutable=1`, and falls back
  to Nix commands instead.
- **Breaking:** The `store` module is now private, so `StoreBackend`,
  `CombinedStoreBackend`, `DbConnection`, `CommandBackend` and
  `query_store_snapshot_with_backend` are no longer public. `StorePathInfo` is
  re-exported from the crate root. Remote stores were only reachable through
  `CommandBackend::store_url(...)`, which `dix snapshot` replaces.
- **Breaking:** Removed the `json` cargo feature. `serde` and `serde_json` are
  now always required.
- **Breaking:** Errors now exit with 2 instead of 1, since `--exit-code` uses 1
  to report that the compared closures differ.
- **Breaking:** `-q`/`--quiet` no longer decreases logging verbosity. It is now
  the `--quiet` of `dix diff` and `dix last`.
- Logs are now written to stderr instead of stdout.
- `RUST_LOG` is no longer read. Use `-v` (repeatable) to show more log output.
- Packages whose version did not change are hidden unless their size changed
  by at least `--min-size-delta` (default 1 MiB). A note at the end of the
  output says how many were hidden. Pass `--full` to `dix diff` or `dix last`
  to show them.
- Names of packages that are not selected are now dimmed, instead of names of
  selected packages being bold.
- **Breaking:** `write_diff_report` takes a `RenderOptions` argument and
  returns the number of hidden package diffs instead of the number written.
- **Breaking:** Removed `query_diff_report`, `query_adjacent_diff_reports` and
  `query_store_snapshot`. Open a `Store` once and use `diff_store_snapshots`
  on the `snapshot` of its `query_snapshot_document` results instead.
- **Breaking:** The `report` and `snapshot` modules are private. Their items
  are still exported from the crate root.
- **Breaking:** `StorePathInfo` exposes public `path` and `nar_size` fields
  instead of `new`, `path()` and `nar_size()`.
- **Breaking:** `StorePath` is created with `TryFrom<String>` instead of
  `TryFrom<PathBuf>`, only accepts paths of the form `/nix/store/<hash>-<name>`
  and dereferences to `Path` instead of `PathBuf`. `StorePath::as_str` returns
  it as a string.
- **Breaking:** Packages without a version, such as flake sources, have a
  `None` version instead of the version `"<none>"`. `VersionAmount::version`
  and the `version` of `VersionDiff::AmountChanged` are `Option<Version>`, and
  their `name` in the JSON output is `null`.
- **Breaking:** `json::display_diff` is replaced by `json::JsonReport`, which
  serializes an already queried report instead of querying and printing it.
- **Breaking:** `DiffReport`, `PathStats` and `PackageSizeDelta` expose public
  fields instead of accessor methods, reverting the 2.0.0 change for
  `DiffReport` and `PathStats`. Read and construct the fields directly, e.g.
  `report.size_old` instead of `report.size_old()`, `stats.added` instead of
  `stats.added_count()` and `PackageSizeDelta { old, new }` instead of
  `PackageSizeDelta::new(old, new)`.
- dix links against the system SQLite instead of bundling its own copy, so
  building it needs `libsqlite3` and its headers.
- **Breaking:** The `dix-diff` crate is merged back into `dix` and is no
  longer published. `DiffStatus`, `Version`, `VersionAmount` and `VersionDiff`
  are still exported from `dix`, and the rest of the diff engine is internal.
- The repository is a single package again, so `cargo install --path .` works.
- **Breaking:** `PackageDiff` holds the version change of a package in
  `change: Option<VersionChange>` instead of the `versions`, `status` and
  `has_omitted_versions` fields, and `VersionChange` is exported from `dix`.
  `change` is `None` for packages whose size changed but whose versions did
  not. `PackageDiff::status()` still reports those as `DiffStatus::Changed`.

## 2.2.0

### Added

- CommandBackend now has an `env()` function to pass environment variables to the executed Nix command.

## 2.1.0

### Added

- Added `StoreSnapshot`, `query_store_snapshot(...)`,
  `query_store_snapshot_with_backend(...)`, and `diff_store_snapshots(...)`
  for users who want to capture store data separately from report generation.
  This lets callers provide snapshots from custom sources, including remote
  machines or persisted snapshot files.
- Added `CommandBackend::store_url(...)` for callers that want command-backed
  queries to target a specific Nix store URI.

### Changed

- Changed store-backed report generation to always query two in-memory store
  snapshots before comparing them. The existing `query_diff_report(...)` API
  continues to work, but now uses the same snapshot comparison path exposed to
  crate users.

## 2.0.1

### Added

- Added proper CI tests for all supported systems, formatting and checks.

### Fixed

- Fixed build failures on aarch64-darwin and failing tests on x86_64-linux.

## 2.0.0

### Added

- Added the `dix-diff` crate for the pure package/version diff engine. This
  crate contains the core diff model and algorithms, but does not depend on any
  Nix-specific data sources or APIs. It is intended for users who want to
  perform package/version diffs without needing to query the Nix store, and for
  users who want to build on top of the diff engine with their own custom data
  sources or APIs.
- Added public diff event types for version-level changes: `VersionDiff`,
  `VersionAmount`, and the `AmountChanged` event for count-only changes.
- Added `PackageSnapshot` and `diff_snapshots` for callers that want to diff
  package/version data without querying the Nix store.
- Added root `dix` re-exports for the main diff model types: `DiffStatus`,
  `Version`, `VersionAmount`, and `VersionDiff`.
- Added exact closure path statistics to reports. Human output now shows old
  and new closure path counts plus exact added and removed store path counts,
  and JSON output includes the same data in the `paths` object.
- Added package size deltas to reports. Human output shows significant
  per-package NAR size changes, and JSON diff entries include old, new, and
  delta size fields in bytes.

### Changed

- Changed the repository layout from a single Cargo package to a workspace.
  Source installs now use `cargo install --path crates/dix`.
- Changed the Rust diff model from separate `old` and `new` version lists to a
  `versions` event list.
- Changed diff statuses from `DiffStatus::Changed(Change::...)` to flat variants
  such as `Changed`, `Mixed`, `Upgraded`, and `Downgraded`.
- Changed version counts to use `VersionAmount` and `VersionDiff::AmountChanged`
  instead of storing counts on `Version`.
- Changed version parsing and status classification to treat Git short or full
  hash suffixes as unordered versions. These changes are now reported as
  changed instead of arbitrary upgrades or downgrades.
- Changed report querying from `DiffReport::query(...)` to the
  `query_diff_report(...)` free function.
- Changed `DiffReport` and `PathStats` to expose read-only accessor methods
  instead of public fields.
- Changed JSON output. Diff entries now contain tagged `versions` events and
  `has_omitted_versions` instead of `old`, `new`, and `has_common_versions`,
  and reports include exact closure path statistics in `paths`.

### Removed

- Removed the old `dix::diff` and `dix::version` module paths.
- Removed `generate_diffs_from_paths(...)` and `match_version_lists(...)` from
  the `dix` public API.
- Removed the public `DiffReport::between(...)` constructor. Store-backed
  reports should be built with `query_diff_report(...)`; pure package/version
  diffs should use `dix-diff`.
- Removed the `Change` enum.
- Removed `Version.amount`.
- Removed direct serde serialization of the public diff model types.

### Breaking Changes

- `cargo install --path .` no longer works because the repository root is now a
  workspace manifest. Use `cargo install --path crates/dix` instead.
- Rust users importing `dix::diff` or `dix::version` must update their imports.
  The main diff model types are re-exported from `dix`; lower-level engine APIs
  live in `dix-diff`.
- Rust users constructing or matching diffs must migrate from the old
  `old`/`new` list model to the new `VersionDiff` event model.
- Rust users matching `DiffStatus::Changed(Change::...)` must migrate to the new
  flat `DiffStatus` variants.
- Rust users reading or writing `Version.amount` must use `VersionAmount` or
  `VersionDiff::AmountChanged` instead.
- Rust users calling `DiffReport::query(...)` must call `query_diff_report(...)`
  instead.
- Rust users calling `DiffReport::between(...)` must use
  `query_diff_report(...)` for store-backed reports or `dix-diff` for pure
  package/version diffs.
- Rust users reading `DiffReport` or `PathStats` fields directly must use the
  new accessor methods instead. Direct construction of `DiffReport` is no
  longer supported.
- Rust users implementing `dix::store::StoreBackend` must implement
  `query_closure_path_info(...)`. The default `query_closure_size(...)`
  implementation now derives aggregate closure size from that path info.
- JSON consumers must update to the new `--output json` schema. The old `old`,
  `new`, and `has_common_versions` fields are no longer emitted, and exact
  closure path statistics are emitted in the new `paths` object. Diff entries
  also include `size_old`, `size_new`, and `size_delta` fields.
