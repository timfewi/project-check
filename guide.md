# Guide

## Add a check to your project

Get `project-check` on your `PATH`, or pass the same arguments through
`nix run github:timfewi/project-check-nix --`. From your project root, create
`.project-checks.json`. For example, in a Python project with `unittest` tests
in `tests/`:

```json
{
  "version": 2,
  "checks": [{
    "name": "unit-tests",
    "argv": ["python3", "-m", "unittest", "discover", "-s", "tests"],
    "requires": ["python3"],
    "timeout_seconds": 60,
    "profiles": ["fast", "full"]
  }]
}
```

```sh
project-check fast --plan        # Is everything needed for the run available?
project-check fast               # Run the baseline and the unit tests.
project-check full --json        # Run the full profile in CI with a JSON report.
project-check watch              # Re-run fast as you edit; stop with Ctrl+C.
```

Put slow checks in `full` only. Put checks you want in both runs in both
profiles. If a run is `blocked`, read the diagnostic and make the required tools
available. If it `failed`, inspect the failing check's output.

**Using Nix?** Pin `github:timfewi/project-check-nix` as a flake input and add
`project-check.packages.${system}.project-check` to your devShell's packages.
Keep `flake.lock` in Git. For checks to use that devShell even when the runner
is launched outside it, use manifest `"version": 3` and add
`"environment": {"kind": "nix-devshell"}` at the top level.

## Keep dependency docs current (optional)

For example, to copy the version from `package.json` into a Markdown file, add
`.dependency-docs.json`:

```json
{
  "version": 1,
  "sources": {"package": {"kind": "json", "path": "package.json"}},
  "templates": [{"source": "VERSION.md.in", "target": "VERSION.md"}]
}
```

Put `Version: {{package.version}}` in `VERSION.md.in`. Run `project-docs --write`
to generate `VERSION.md`, or `project-docs` to check for drift without writing.
Edit the template, not the generated file.

## Work on this repository

- `just rust` checks formatting, runs Clippy, and tests the working-tree Rust.
- `just fast` runs the full repository gate, including the Python baseline.
- If `just` is not installed, enter the pinned shell with
  `nix develop --no-write-lock-file` first. Use `just` to list all recipes.

See the [contract](contract.md) for all settings and result meanings.
