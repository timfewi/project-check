import { lutimesSync, mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";

const checker = "@checkLockfiles@/bin/check-lockfiles";
const day = 24 * 60 * 60 * 1000;

function fatal(name, description, id) {
  return {
    level: "fatal",
    package: name,
    description,
    url: id ? "https://osv.dev/vulnerability/" + encodeURIComponent(id) : "https://osv.dev/",
  };
}

function fresh(database) {
  const stat = statSync(database, { throwIfNoEntry: false });
  if (!stat?.isFile() || !stat.size) return false;
  const age = Date.now() - stat.mtimeMs;
  return age >= 0 && age < day;
}

function check(packages, directory) {
  const cache = process.env.XDG_CACHE_HOME || join(homedir(), ".cache");
  const database = join(cache, "osv-scalibr/npm/all.zip");
  const refresh = !fresh(database);
  const args = [checker];
  if (refresh) args.push("--refresh");
  args.push("--json", "bun.lock");

  // Bun has resolved the new graph but may not have written a lockfile yet.
  // Distinct keys preserve multiple versions and scoped names in the scan.
  const expected = new Set(packages.map(({ name, version }) => name + "@" + version));
  const entries = Object.fromEntries(
    Array.from(expected, (spec, i) => ["item-" + i, [spec, "", {}, ""]]),
  );
  writeFileSync(join(directory, "bun.lock"), JSON.stringify({
    lockfileVersion: 1, workspaces: { "": { name: "scan" } }, packages: entries,
  }), { mode: 0o600 });

  console.error("project-check: checking " + expected.size + " resolved npm versions with OSV" +
    (refresh ? " (refreshing database)" : ""));
  const result = Bun.spawnSync(args, {
    cwd: directory,
    env: { ...process.env, OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY: cache },
    stdout: "pipe", stderr: "pipe",
  });
  if (result.exitCode !== 0 && result.exitCode !== 1) {
    console.error(result.stderr.toString());
    throw new Error("OSV database or scanner unavailable");
  }
  const findings = [];
  for (const source of JSON.parse(result.stdout.toString()).results) {
    for (const item of source.packages) {
      const { name, version, ecosystem } = item.package;
      if (ecosystem !== "npm") continue;
      expected.delete(name + "@" + version);
      for (const { id } of item.vulnerabilities ?? []) {
        findings.push(fatal(name, name + "@" + version + " matches " + id, id));
      }
    }
  }
  if (expected.size || (result.exitCode !== 0 && !findings.length)) {
    throw new Error("Incomplete OSV coverage for resolved packages");
  }
  // OSV can validate an unchanged snapshot without rewriting the archive.
  // Record that successful refresh only after validating the full report.
  if (refresh && !fresh(database)) {
    const now = new Date();
    lutimesSync(database, now, now);
  }
  return findings;
}

export const scanner = {
  version: "1",
  async scan({ packages }) {
    const registry = [];
    for (const pkg of packages) {
      if (Bun.semver.satisfies(pkg.version, pkg.version)) {
        registry.push(pkg);
      } else {
        console.error("project-check: review non-registry source separately for " + pkg.name);
      }
    }
    if (!registry.length) return [];
    let directory;
    try {
      directory = mkdtempSync(join(tmpdir(), "project-check-bun-"));
      return check(registry, directory);
    } catch (error) {
      console.error("project-check:", error.message);
      return [fatal(registry[0].name, "OSV verification failed. Check the scanner and database.")];
    } finally {
      if (directory) rmSync(directory, { recursive: true, force: true });
    }
  },
};
