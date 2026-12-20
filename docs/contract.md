# Contract

Run commands from the project root. See the [guide](guide.md) for examples.

| Command | What it does |
| --- | --- |
| `project-check baseline` | Run the portable Semgrep rules. No manifest needed. |
| `project-check fast` / `full` | Run the baseline and checks tagged with that profile. `full` does not implicitly include `fast`. |
| `project-check watch` | Run `fast` on startup and after batched edits. An invalid manifest blocks checks until repaired. |
| `project-check migrate` | Preview a schema upgrade if needed; add `--write` to apply it. No checks run. |

- `--plan` checks prerequisites, not results. It may evaluate the declared
  devShell, but runs no checks and does not render docs. `ready` is not `passed`.
- `--plan --changed` adds Git relevance for tracked and untracked, non-ignored
  paths. A check without `input_paths` is `unknown`, including the automatic
  documentation check. Changes to `.project-checks.json`, `flake.nix`, or
  `flake.lock` mark all checks affected. The baseline is always required;
  relevance never skips checks.
- `--json` emits a version 1 runner report (one JSON object per report in watch).
  A passing run or ready plan exits `0`; failure or a blocker exits `1`.
  Failure takes precedence over a blocker. CLI usage errors exit `2`.
  A migration preview that finds an upgrade is needed exits `1`.
- `blocked` means a prerequisite is missing or unusable, not that the code
  passed. A check timeout or output overflow fails the check. A baseline with
  no supported files is `not applicable`; parser errors fail it. A run with
  no applicable checks does not pass.

## Portable baseline

| Source | Patterns checked |
| --- | --- |
| Python | Shell execution, disabled TLS verification, unsafe YAML loaders and formatted SQL |
| JavaScript and TypeScript | Disabling TLS verification in selected Node.js APIs or the environment |
| Go and Rust | Disabling certificate or hostname checks in selected client APIs |
| Bash and `package.json` scripts | Piping downloads into shells and disabling selected npm or Bun verification checks |

Only a `WARNING` from `python-review-formatted-sql` is advisory. All other
findings and parser errors fail the scan. The JSON field `language_coverage`
lists the supported languages. The `json` entry covers only scripts in
`package.json`. `scanned_files` counts distinct file paths reported by Semgrep.
Invalid paths or findings with no scanned files block the baseline with
`scanner_report` unless a failure already takes precedence. An empty scan with
no findings or errors is `not applicable`.

## Compact JSON for agents

`--summary` implies JSON for `baseline`, `fast`, `full` and `watch`. It can
appear with `--json` in either order. Plans and migrations reject it. Watch
flushes one JSON object per report. Execution, limits and exit codes stay the
same as for full JSON.

- `mode` is `summary`. `counts` groups all check records by `passed`, `failed`,
  `blocked` and `not applicable`. Use the top-level `status` for the verdict.
  When every check is inapplicable the run fails with
  `reason: "no_applicable_checks"`. A runner error can block the run before
  any check starts, with top-level `diagnostics` and zero counts.
- Each check keeps its name, status, return code and duration when available.
  Nonzero `warning_count` includes expected warnings. The summary omits
  warning declarations and replaces scanner arrays with `finding_count`
  (including advisories), `advisory_count` and `parser_error_count`.
- Failed and blocked checks retain diagnostic excerpts. Shared environment
  errors appear once under `environment`. Excerpts use up to 4 KiB each and
  16 KiB total in report order, measured in UTF-8 before JSON escaping.
  Long excerpts keep the beginning and end. When space runs out the excerpt
  can be empty. `excerpt_truncated` and `diagnostic_bytes` identify shortened
  text and its original size. Only `output_truncated` indicates a capture or
  aggregate report overflow. Check names and metadata are outside this budget.

Both JSON run formats supply machine-readable check reasons. Consumers should
preserve the reported status if they encounter a new reason.

| Category | Reasons |
| --- | --- |
| Prerequisites | `working_directory`, `environment`, `missing_programs`, `rules_unavailable` |
| Command or host | `start_error`, `command_unavailable`, `toolchain`, `resource_exhausted`, `exit_status` |
| Policy or scanner | `warning_policy`, `baseline_findings`, `parser_errors`, `scanner_report` |
| Limits | `timeout`, `output_limit`, `report_limit` |

## `.project-checks.json`

Use a supported `version` (1–3) and a nonempty `checks` array. The schema
rejects unknown fields. Upgrade old runners before relying on newer fields.

| Field | Meaning |
| --- | --- |
| `name`, `argv` | Unique lowercase name; program and arguments as a JSON string array. No shell expansion. |
| `requires`, `profiles` | Nonempty arrays of required programs and selected profiles (`fast`, `full`). |
| `timeout_seconds`, `cwd` | Required timeout in `(0, 3600]`; optional directory within the project (default `.`). |
| `watch_ignore` | Top-level glob list for watch. The manifest itself stays watched. |
| `input_paths` (v2+) | Exact relative files or directories ending in `/`. No globs. Used only for changed plans. |
| `warnings`, `expected_warnings` (v2+) | Warning policy and exact-line exceptions. See below. |
| `environment` (v3) | Optional `{"kind":"nix-devshell"}`. `shell` defaults to `default`; `timeout_seconds` defaults to `600`. |

The declared Nix devShell must return UTF-8 JSON and export a `PATH` with at
least one nonempty entry. The runner appends the caller's `PATH` only after
checking the devShell's value.

`warnings` can be `report` (show warnings) or `fail` (fail on unexpected
warnings). A check's policy overrides the manifest default, which is `fail` in
v1 and `report` in v2/v3. A check with `expected_warnings` implies `fail` and
cannot use `report`. Each exception has an exact `message` line, a `reason`, and
a `max_count`. Detection ignores ANSI color and style codes, but exceptions
match the original line, including those codes. A single trailing line ending
is ignored. No warning exception can turn a nonzero command exit into a pass.

## `.dependency-docs.json`

Use `version: 1`, named `sources`, and `templates` with `source` and `target`
paths. Source kinds are `json` and `toml` (with `path`), `python-literal` (with
`path` and a top-level `symbol`), or `nix` (with an `attribute`). Templates use
`{{source.key}}`, optionally with `| json` or `| table`. Paths must stay inside
the project without symlinks. Targets must be `.md` files in existing directories.

For `python-literal`, the renderer parses the whole module with Ruff's Rust
parser and reads the first plain top-level assignment to the named symbol.
It never imports the module. Chained assignments work. Annotations, computed
values and interpolated strings cannot supply the literal. Strings must be
representable as UTF-8. Integer literals retain their exact value in every
supported base. Floats and complex components use binary64. Equal dictionary
keys keep the first key and the last value, so `True`, `1` and `1.0` share
one entry. The `table` filter requires mutually comparable keys.

`project-docs` reads without writing and exits `1` for stale output.
`project-docs --write` refreshes only the declared targets. `fast`, `full`, and
`watch` runs do this automatically when the manifest exists; `baseline` and
`--plan` never write docs. Nothing is staged or published.
