// Read inventories as data. Never evaluate project code or run package managers.
import { createHash } from "node:crypto";
import {
  lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync,
  rmSync, statSync, writeFileSync, lutimesSync,
} from "node:fs";
import { homedir, tmpdir } from "node:os";
import { basename, dirname, join, relative, resolve } from "node:path";

const checker = "@checker@";
const yq = "@yq@";
let root = process.argv[2];
const args = process.argv.slice(3);
if (args.length === 1 && ["--help", "-h"].includes(args[0])) {
  console.log("Usage: check-supply-chain [LOCKFILE...]");
  console.log("Check the listed inventories or discover all supported files in the current project.");
  console.log("Example: check-supply-chain Cargo.lock ui/package-lock.json");
  process.exit(0);
}
const compile = args[0] === "--compile";
const scope = new Map([["--automatic-uv", "PyPI"], ["--automatic-npm", "npm"]]).get(args[0]);
const automatic = compile || !!scope || args[0] === "--automatic";
if (automatic) args.shift();
const cache = process.env.XDG_CACHE_HOME || join(homedir(), ".cache");
const reports = join(cache, "project-check", "supply-chain");
const ecosystems = new Map([
  ["Cargo.lock", "crates.io"], ["uv.lock", "PyPI"], ["pylock.toml", "PyPI"],
  ["requirements.txt", "PyPI"], ["poetry.lock", "PyPI"], ["Pipfile.lock", "PyPI"],
  ["go.mod", "Go"], ["gradle.lockfile", "Maven"], ["verification-metadata.xml", "Maven"],
  ["package-lock.json", "npm"], ["bun.lock", "npm"], ["pnpm-lock.yaml", "npm"],
  ["yarn.lock", "npm"],
]);
const nixLocks = new Set(["flake.lock", "devenv.lock"]);
const skip = new Set(["node_modules", "vendor", "target", "dist", "build", "result", "__pycache__", "venv"]);
const digest = value => createHash("sha256").update(value).digest("hex");
const dbPath = ecosystem => join(cache, "osv-scalibr", ecosystem, "all.zip");
const stat = file => statSync(file, { throwIfNoEntry: false });
const text = file => readFileSync(file, "utf8");

function discover(dir, files, nested = false) {
  const entries = readdirSync(dir, { withFileTypes: true });
  if (nested && entries.some(e => e.name === ".git")) return;
  for (const entry of entries) {
    const name = entry.name;
    const file = join(dir, name);
    if (entry.isDirectory()) {
      if (!name.startsWith(".") && !skip.has(name)) discover(file, files, true);
    } else if (nixLocks.has(name) || ecosystems.has(name)) {
      if (scope && ecosystems.get(name) !== scope) continue;
      if (name !== "verification-metadata.xml" || basename(dir) === "gradle") files.push(file);
    }
  }
}

function nixPins(contents) {
  const { root, nodes, version } = JSON.parse(contents);
  if (Array.isArray(nodes) || !Number.isInteger(version) || typeof root !== "string" || !Object.hasOwn(nodes, root)
      || !nodes[root] || typeof nodes[root] !== "object") throw Error("invalid lock graph");
  let local = 0;
  for (const [key, node] of Object.entries(nodes)) {
    for (const target of Object.values(node.inputs ?? {})) {
      if (typeof target === "string" && !Object.hasOwn(nodes, target)) {
        throw Error("missing lock node " + JSON.stringify(target));
      }
    }
    if (key === root) continue;
    const pin = node.locked;
    if (pin?.type === "path" && pin.path) { local++; continue; }
    if (!pin?.type || !/^sha256-[A-Za-z0-9+/]{43}=$/.test(pin.narHash)
        || Buffer.from(pin.narHash.slice(7), "base64").every(byte => byte === 0)) {
      throw Error("missing or malformed source hash for " + JSON.stringify(key));
    }
    if (["git", "github", "gitlab", "sourcehut"].includes(pin.type)
        && (!/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(pin.rev) || /^0+$/.test(pin.rev))) {
      throw Error("missing or invalid commit for " + JSON.stringify(key));
    }
    if (/^(http|git):\/\//i.test(pin.url ?? "")) throw Error("insecure remote URL");
  }
  if (local) console.error("project-check: review " + local + " local Nix path inputs separately");
  return Object.keys(nodes).length - 1 - local;
}

function gradleInventory(contents) {
  const result = Bun.spawnSync([yq, "-p=xml", "-o=json", ".verification-metadata.components.component", "-"],
    { stdin: Buffer.from(contents), stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) throw Error("invalid Gradle verification metadata");
  return [JSON.parse(result.stdout.toString())].flat().map(component => {
    const fields = ["group", "name", "version"].map(key => component["+@" + key]);
    if (fields.some(value => !value || /[\s:=]/.test(value))) throw Error("invalid Maven coordinates");
    return fields.join(":") + "=metadata";
  }).join("\n") + "\n";
}

function summarize(result) {
  if (result.exitCode !== 0 && result.exitCode !== 1) {
    throw Error("OSV scan failed. Check the inventory and the local advisory database.");
  }
  const packages = JSON.parse(result.stdout.toString()).results.flatMap(source => source.packages);
  const findings = [];
  for (const item of packages) {
    for (const vuln of item.vulnerabilities ?? []) {
      const malware = [vuln.id, ...(vuln.aliases ?? [])].some(id => id.startsWith("MAL-"));
      findings.push({ id: vuln.id, malware, name: item.package.name, version: item.package.version });
    }
  }
  if (result.exitCode && !findings.length) throw Error("incomplete OSV report");
  return { count: packages.length, findings };
}

function cachedReport(path) {
  try {
    const report = JSON.parse(text(path));
    if (Number.isSafeInteger(report?.count) && report.count > 0 &&
        Array.isArray(report.findings) && report.findings.every(finding =>
          finding && typeof finding.id === "string" && typeof finding.name === "string" &&
          typeof finding.version === "string" && typeof finding.malware === "boolean" &&
          (!finding.id.startsWith("MAL-") || finding.malware))) return report;
  } catch (error) {
    if (error.code !== "ENOENT" && !(error instanceof SyntaxError)) throw error;
  }
  // An invalid or missing summary requires a new scan of the inventory.
}

function scan(name, contents, ecosystem) {
  const inputHash = digest(contents);
  const inventory = name;
  const db = dbPath(ecosystem);
  const metadata = stat(db);
  const age = Date.now() - metadata?.mtimeMs;
  const refresh = !(metadata?.size && age >= 0 && age < 86400000);
  if (refresh && (process.env.PROJECT_CHECK_OFFLINE === "1" || process.env.CARGO_NET_OFFLINE === "true")) {
    throw Error("offline mode requires a fresh OSV database for " + ecosystem);
  }
  const fingerprint = () => {
    const info = stat(db);
    if (!info?.size) throw Error("missing OSV snapshot for " + ecosystem);
    return join(reports, digest(JSON.stringify([import.meta.path, inventory, inputHash,
      info.ino, info.size, info.ctimeMs])));
  };
  if (!refresh) {
    const previous = cachedReport(fingerprint());
    if (previous) return previous;
  }
  if (automatic && !compile) {
    console.error("project-check: checking " + name + " against OSV" + (refresh ? " (refreshing)" : ""));
  }
  const dir = mkdtempSync(join(tmpdir(), "project-check-"));
  try {
    if (name === "verification-metadata.xml") {
      contents = gradleInventory(contents);
      name = "gradle.lockfile";
    }
    writeFileSync(join(dir, name), contents, { mode: 0o600 });
    const args = [checker];
    if (refresh) args.push("--refresh");
    args.push("--json", name);
    const report = summarize(Bun.spawnSync(args, {
      cwd: dir, stdout: "pipe", stderr: "pipe",
      env: { ...process.env, OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY: cache },
    }));
    if (refresh) {
      const now = new Date();
      lutimesSync(db, now, now);
    }
    mkdirSync(reports, { mode: 0o700, recursive: true });
    const target = fingerprint();
    const temp = target + "." + process.pid;
    writeFileSync(temp, JSON.stringify(report), { mode: 0o600, flag: "wx" });
    renameSync(temp, target);
    return report;
  } finally {
    rmSync(dir, { force: true, recursive: true });
  }
}

function verify(file) {
  const name = basename(file);
  const label = JSON.stringify(relative(root, file));
  if (!lstatSync(file).isFile()) throw Error("expected a regular file");
  const contents = text(file);
  if (nixLocks.has(name)) {
    const count = nixPins(contents);
    if (!automatic) console.error(label + ": " + count + " remote input pins checked");
    return;
  }
  const ecosystem = ecosystems.get(name);
  if (!ecosystem) throw Error("unsupported lockfile");
  if (name === "go.mod" && !/^\s*require\s/m.test(contents) && /^module\s+\S+/m.test(contents)) {
    if (!automatic) console.error(label + ": no required modules");
    return;
  }
  if (name === "Cargo.lock") {
    const { package: crates } = Bun.TOML.parse(contents);
    if (!Array.isArray(crates) || !crates.length) throw Error("invalid Cargo lockfile");
    if (!crates.some(pkg => pkg.source)) {
      if (!automatic) console.error(label + ": no external crates");
      return;
    }
  }
  const { count, findings } = scan(name, contents, ecosystem);
  if (!count) {
    throw Error("no recognized packages");
  }
  if (!automatic) console.error(label + ": " + count + " resolved packages checked");
  if (automatic && !compile && findings.some(finding => !finding.malware)) {
    const total = findings.filter(finding => !finding.malware).length;
    console.error("project-check: " + label + " has " + total + " advisories. Run check-supply-chain for details.");
  }
  for (const finding of findings) {
    if (automatic && !finding.malware) continue;
    const reason = finding.malware ? "blocked" : "advisory";
    console.error("project-check: " + reason + " " + label + " " +
      JSON.stringify(finding.name + "@" + finding.version) + " " + finding.id);
    if (finding.malware) process.exitCode = 1;
  }
}

if (automatic && !args.length) {
  // Avoid walking unrelated directories for global tool invocations.
  while (!stat(join(root, ".git")) && !["flake.nix", "devenv.nix", "pyproject.toml",
    "package.json", "Cargo.toml", "go.mod", "settings.gradle", "settings.gradle.kts"].some(name => stat(join(root, name)))) {
    if (root === "/" || root === homedir()) process.exit(0);
    root = dirname(root);
  }
}
if (!args.length && (root === "/" || root === homedir())) {
  console.error("Run check-supply-chain from the project directory.");
  process.exit(2);
}
const files = args.map(arg => resolve(root, arg));
if (!files.length) discover(root, files);
if (!files.length && !automatic) {
  console.error("No supported lockfiles found. Run check-supply-chain from a project directory.");
  process.exitCode = 2;
}
for (const file of files.sort()) {
  try {
    verify(file);
  } catch (error) {
    console.error("project-check: blocked " + JSON.stringify(relative(root, file)) + " " + error.message);
    process.exitCode = 1;
  }
}
