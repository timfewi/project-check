{ pkgs, supplyChain }:
pkgs.runCommand "project-supply-chain-test"
  {
    nativeBuildInputs = [
      pkgs.python3
      pkgs.shellcheck
    ];
  }
  ''
    export HOME="$TMPDIR/home"
    export XDG_CACHE_HOME="$TMPDIR/cache"
    mkdir -p "$HOME" "$XDG_CACHE_HOME" project/gradle tools
    python3 - <<'PY'
    import json
    from pathlib import Path
    from zipfile import ZipFile

    for ecosystem, name in [
        ("crates.io", "fixture"), ("PyPI", "fixture"),
        ("Go", "example.invalid/fixture"), ("Maven", "org.example:fixture"),
        ("npm", "fixture"),
    ]:
        root = Path("cache/osv-scalibr") / ecosystem
        root.mkdir(parents=True)
        with ZipFile(root / "all.zip", "w") as archive:
            for version, identifier in (("1.0.0", "MAL-2026-1234567"), ("1.0.1", "TEST-123")):
                record = {
                    "schema_version": "1.6.0", "id": identifier,
                    "modified": "2026-01-02T00:00:00Z", "summary": "Test record",
                    "affected": [{"package": {"ecosystem": ecosystem, "name": name},
                                  "versions": [version]}],
                }
                archive.writestr(identifier + ".json", json.dumps(record))
    PY
    cat > project/uv.lock <<'EOF'
    version = 1
    revision = 3
    requires-python = ">=3.11"
    [[package]]
    name = "fixture"
    version = "1.0.0"
    source = { registry = "https://pypi.org/simple" }
    EOF
    echo 'fixture==1.0.0' > project/requirements.txt
    cat > project/go.mod <<'EOF'
    module example.invalid/app
    go 1.24
    require example.invalid/fixture v1.0.0
    EOF
    cat > project/Cargo.lock <<'EOF'
    version = 4
    [[package]]
    name = "fixture"
    version = "1.0.0"
    source = "registry+https://github.com/rust-lang/crates.io-index"
    EOF
    echo 'org.example:fixture:1.0.0=compileClasspath' > project/gradle.lockfile
    cat > project/gradle/verification-metadata.xml <<'EOF'
    <verification-metadata><components>
      <component group="org.example" name="fixture" version="1.0.0" />
    </components></verification-metadata>
    EOF
    echo '{"lockfileVersion":1,"workspaces":{"":{"name":"app"}},"packages":{"fixture":["fixture@1.0.0","",{},""]}}' > project/bun.lock
    echo '{"version":7,"root":"root","nodes":{"root":{},"test":{"locked":{"type":"github","rev":"bad"}}}}' > project/flake.lock
    echo '{"version":7,"root":"root","nodes":{"root":{}}}' > project/devenv.lock
    touch project/flake.nix
    bin=${supplyChain}/bin
    compiler=${supplyChain}/share/project-check/rustc-wrapper
    shellcheck "$bin/nix" "$bin/check-supply-chain" "$compiler"
    cat > tools/fake <<'EOF'
    #!${pkgs.bash}/bin/bash
    touch called
    cat
    EOF
    chmod +x tools/fake
    for cmd in nix uv devenv just npm; do ln -s fake "tools/$cmd"; done
    export PATH="$bin:$PWD/tools:$PATH"
    cd project
    blocked() {
      local expected=$1
      shift
      if "$@" >log 2>&1 || [[ -e called ]]; then
        cat log >&2
        exit 1
      fi
      grep -F "$expected" log || { cat log >&2; exit 1; }
    }
    blocked 'source hash' check-supply-chain flake.lock
    sed -i 's/"rev":"bad"/"narHash":"sha256-3GnIGIy15bMduoS9RnWqKTmsJLWThla42UFtm0S7+us=","rev":"bad"/' flake.lock
    blocked 'invalid commit' check-supply-chain flake.lock
    cp devenv.lock flake.lock
    for f in Cargo.lock go.mod uv.lock requirements.txt gradle.lockfile gradle/verification-metadata.xml bun.lock; do
      blocked MAL-2026-1234567 check-supply-chain "$f"
    done
    blocked MAL-2026-1234567 nix develop
    blocked MAL-2026-1234567 devenv shell
    blocked MAL-2026-1234567 just build
    blocked MAL-2026-1234567 uv sync
    blocked MAL-2026-1234567 npm ci
    CARGO_MANIFEST_DIR=$PWD blocked MAL-2026-1234567 "$compiler" ../tools/fake

    # Rebuild damaged summaries from the local database, including blockers.
    for report in "$XDG_CACHE_HOME/project-check/supply-chain/"*; do
      echo '{' > "$report"
    done
    blocked MAL-2026-1234567 uv sync
    blocked MAL-2026-1234567 npm ci
    blocked MAL-2026-1234567 nix develop -c tool --help
    blocked MAL-2026-1234567 just build --help

    # A help request or environment inspection must not need a healthy project.
    check-supply-chain --help | grep -F 'Usage: check-supply-chain'
    echo input | npm install --help | grep -Fx input
    echo input | uv sync -h | grep -Fx input
    echo input | uv pip list | grep -Fx input
    echo input | nix develop --help | grep -Fx input
    echo input | nix flake check --help | grep -Fx input

    # Isolate package-manager checks while retaining the whole-project gate.
    sed -i 's/1\.0\.0/1.0.2/g' uv.lock requirements.txt
    echo input | uv sync | grep -Fx input
    rm called
    blocked MAL-2026-1234567 npm ci
    sed -i 's/1\.0\.0/1.0.2/g' bun.lock
    sed -i 's/1\.0\.2/1.0.0/g' uv.lock
    echo input | npm ci | grep -Fx input
    rm called
    blocked MAL-2026-1234567 uv pip install fixture
    blocked MAL-2026-1234567 just build
    sed -i 's/1\.0\.0/1.0.1/g' Cargo.lock
    check-supply-chain Cargo.lock > log 2>&1
    grep -F 'TEST-123' log
    sed -i 's/1\.0\.[01]/1.0.2/g' Cargo.lock uv.lock go.mod requirements.txt gradle.lockfile gradle/verification-metadata.xml bun.lock
    check-supply-chain
    for report in "$XDG_CACHE_HOME/project-check/supply-chain/"*; do
      echo '{"count":1,"findings":[null]}' > "$report"
    done
    check-supply-chain
    echo input | nix develop | grep -Fx input
    test -e called
    touch -d '2 days ago' "$XDG_CACHE_HOME/osv-scalibr/PyPI/all.zip"
    echo input | npm ci --offline | grep -Fx input
    if uv sync --offline >log 2>&1; then exit 1; fi
    grep -F 'offline mode requires' log
    echo 'invalid' > "$XDG_CACHE_HOME/osv-scalibr/crates.io/all.zip"
    if check-supply-chain Cargo.lock; then exit 1; fi
    touch "$out"
  ''
