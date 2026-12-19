# Architecture

This repo ships two Rust command-line tools for `x86_64-linux` and
`aarch64-linux`: `project-check` runs checks, and `project-docs` keeps Markdown
in sync with dependency versions. The Nix package for the runner includes both
binaries and pins Semgrep, its rules, and the CA bundle.

## How a run works

1. [`cli.rs`](../src/cli.rs) and [`manifest.rs`](../src/manifest.rs) use the current
   directory as the project root and validate `.project-checks.json` when the
   selected command needs it. The runner does not search for a project or
   invent checks for its toolchain.
2. [`runner.rs`](../src/runner.rs) runs Semgrep against the packaged
   [portable rules](../.semgrep/portable). The [contract](contract.md#portable-baseline)
   lists the language coverage and blocking policy. Dependency checks use a
   [separate command](guide.md#check-lockfiles-before-installing) so the baseline
   needs no advisory database or network access.
3. [`environment.rs`](../src/environment.rs) loads the declared Nix devShell, if any,
   once per run or plan. It uses exported variables, with the devShell's `PATH`
   first, without executing shell hooks. The baseline uses neither.
4. If `.dependency-docs.json` exists, a `fast` or `full` run uses
   [`project-docs`](../src/docs.rs) to refresh the declared Markdown before the
   project checks. The renderer reads files or an explicit offline Nix attribute.
   It reads Python literals without importing or running Python code.
5. The runner starts each selected command directly with its argument list.
   [`process.rs`](../src/process.rs) bounds time and captured output and cleans up
   the owned process group on timeout or interruption.
6. [`diagnostics.rs`](../src/diagnostics.rs) classifies command output and counts
   exact warning exceptions. [`report.rs`](../src/report.rs) accounts for the
   encoded size of each full record before projecting a summary. It reserves
   space for later check identities and computes the verdict for all formats.

[`watch.rs`](../src/watch.rs) polls the filesystem and batches edits into `fast`
runs. [`git.rs`](../src/git.rs) is used for `--plan --changed` only; it never
filters an actual run.

**Trust boundary:** Direct execution is not a sandbox. Run checks and evaluate
Nix only in projects you trust. Commands can access the caller's files and
network; process cleanup cannot stop descendants that leave the process group.

See the [contract](contract.md) for what the CLI guarantees or the
[guide](guide.md) to get started.
