{
  pkgs,
  checkLockfiles,
  bunPolicy,
}:
pkgs.runCommand "check-lockfiles-test"
  {
    nativeBuildInputs = [
      checkLockfiles
      pkgs.python3
      (import ../bun.nix pkgs)
    ];
  }
  ''
    export HOME="$TMPDIR/home"
    export OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY="$TMPDIR/db"
    mkdir -p "$HOME" affected "safe project"
    python3 - <<'PY'
    import json
    import os
    import zipfile
    from pathlib import Path

    for ecosystem in ("npm", "crates.io"):
        folder = Path(os.environ["OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY"]) / "osv-scalibr" / ecosystem
        folder.mkdir(parents=True)
        record = {
            "schema_version": "1.6.0",
            "id": "MAL-2026-1234567",
            "modified": "2026-01-02T00:00:00Z",
            "summary": "Synthetic lockfile test",
            "affected": [{
                "package": {"ecosystem": ecosystem, "name": "project-check-fixture"},
                "versions": ["1.0.0"],
            }],
        }
        with zipfile.ZipFile(folder / "all.zip", "w") as archive:
            archive.writestr(record["id"] + ".json", json.dumps(record))
    PY

    cat > affected/package-lock.json <<'EOF'
    {
      "lockfileVersion": 3,
      "packages": {
        "": {"dependencies": {"project-check-fixture": "1.0.0"}},
        "node_modules/project-check-fixture": {
          "version": "1.0.0",
          "resolved": "https://registry.npmjs.org/project-check-fixture/-/project-check-fixture-1.0.0.tgz"
        }
      }
    }
    EOF
    cat > affected/bun.lock <<'EOF'
    {
      "lockfileVersion": 1,
      "workspaces": {
        "": {"name": "example", "dependencies": {"project-check-fixture": "1.0.0"}},
      },
      "packages": {
        "project-check-fixture": ["project-check-fixture@1.0.0", "", {}, "sha512-test"],
      }
    }
    EOF
    cat > affected/Cargo.lock <<'EOF'
    version = 4

    [[package]]
    name = "project-check-fixture"
    version = "1.0.0"
    source = "registry+https://github.com/rust-lang/crates.io-index"
    EOF
    cat > affected/osv-scanner.toml <<'EOF'
    [[IgnoredVulns]]
    id = "MAL-2026-1234567"
    reason = "The external policy must take precedence."
    EOF

    expect_failure() {
      if check-lockfiles "$@" >log 2>&1; then
        cat log >&2
        exit 1
      fi
    }

    for file in bun.lock package-lock.json Cargo.lock; do
      sed 's/1\.0\.0/1.0.1/g' "affected/$file" > "safe project/$file"
      check-lockfiles "safe project/$file"
      expect_failure "safe project/$file" "affected/$file"
      grep -F 'MAL-2026-1234567' log
    done

    expect_failure
    expect_failure missing.lock
    echo '{"packages":{"node_modules/unresolved":{"version":"1.0.0"}}}' > package-lock.json
    expect_failure package-lock.json
    grep -F 'missing resolved' log
    echo '{}' > package-lock.json
    expect_failure "safe project/bun.lock" package-lock.json
    OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY="$TMPDIR/missing" expect_failure "safe project/bun.lock"
    expect_failure --json affected/bun.lock affected/Cargo.lock
    export XDG_CONFIG_HOME="$HOME/.config"
    export XDG_CACHE_HOME="$TMPDIR/db"
    mkdir -p "$XDG_CONFIG_HOME"
    ln -s ${bunPolicy} "$XDG_CONFIG_HOME/.bunfig.toml"
    cd affected
    echo '{"name":"example","dependencies":{"project-check-fixture":"1.0.0"}}' > package.json
    if bun install --frozen-lockfile --registry http://127.0.0.1:1 >log 2>&1; then
      exit 1
    fi
    grep -F 'MAL-2026-1234567' log || { cat log >&2; exit 1; }
    test ! -e node_modules/project-check-fixture

    cat > verify.mjs <<'EOF'
    import assert from "node:assert/strict";
    const policy = Bun.TOML.parse(await Bun.file("${bunPolicy}").text());
    assert.equal(policy.install.ignoreScripts, true);
    assert.equal(policy.install.minimumReleaseAge, 259200);
    const { scanner } = await import(policy.install.security.scanner);
    const clean = { name: "project-check-fixture", version: "1.0.1" };
    const scoped = { name: "@example/fixture", version: "1.0.0-beta.1" };
    const affected = { ...clean, version: "1.0.0" };
    assert.deepEqual(await scanner.scan({ packages: [clean, scoped] }), []);
    const findings = await scanner.scan({ packages: [affected, clean, scoped] });
    assert.equal(findings.length, 1);
    assert.equal(findings[0].level, "fatal");
    assert.equal(findings[0].package, affected.name);
    assert.match(findings[0].description, /MAL-2026-1234567/);
    EOF
    bun verify.mjs
    echo 'invalid archive' > "$XDG_CACHE_HOME/osv-scalibr/npm/all.zip"
    if bun install --frozen-lockfile --registry http://127.0.0.1:1 >log 2>&1; then
      exit 1
    fi
    grep -F 'OSV verification failed' log || { cat log >&2; exit 1; }
    test ! -e node_modules/project-check-fixture
    touch "$out"
  ''
