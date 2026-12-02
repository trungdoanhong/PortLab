#!/usr/bin/env node
// Set the PortLab version everywhere it lives. No dependencies.
//
//   node scripts/bump-version.mjs 1.2.0          # write the new version
//   node scripts/bump-version.mjs --check        # verify all files agree
//   node scripts/bump-version.mjs --check 1.2.0  # ...and equal 1.2.0 (used by CI on tags)
//
// Files:
//   Cargo.toml               [workspace.package] version  (all crates inherit it)
//   Cargo.lock               entries of the workspace crates
//   package.json             "version"
//   package-lock.json        top-level "version" and packages[""].version
//   src-tauri/tauri.conf.json "version" — only if the key exists; otherwise Tauri
//                            already uses the Cargo version.

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const SEMVER =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;
const WORKSPACE_CRATES = ["portlab", "portlab-core", "portlab-virtual-device"];

const p = (rel) => join(root, rel);
const read = (rel) => readFileSync(p(rel), "utf8");

function die(msg) {
  console.error(`bump-version: ${msg}`);
  process.exit(1);
}

/** Locate the `version = "..."` line inside [workspace.package]. */
function cargoVersionMatch(text) {
  const section = /^\[workspace\.package\][^\n]*\n([\s\S]*?)(?=^\[|(?![\s\S]))/m.exec(text);
  if (!section) return null;
  const inner = /^version\s*=\s*"([^"]*)"/m.exec(section[1]);
  if (!inner) return null;
  const start = section.index + section[0].indexOf(section[1]) + inner.index;
  return { version: inner[1], start, end: start + inner[0].length };
}

/** Write JSON back keeping 2-space indentation and the trailing newline. */
function writeJson(rel, obj) {
  writeFileSync(p(rel), JSON.stringify(obj, null, 2) + "\n");
}

function current() {
  const out = {};
  const cargo = cargoVersionMatch(read("Cargo.toml"));
  if (!cargo) die("Cargo.toml has no [workspace.package] version");
  out["Cargo.toml"] = cargo.version;
  out["package.json"] = JSON.parse(read("package.json")).version;
  if (existsSync(p("package-lock.json"))) {
    out["package-lock.json"] = JSON.parse(read("package-lock.json")).version;
  }
  if (existsSync(p("src-tauri/tauri.conf.json"))) {
    const conf = JSON.parse(read("src-tauri/tauri.conf.json"));
    if (typeof conf.version === "string") out["src-tauri/tauri.conf.json"] = conf.version;
  }
  return out;
}

function check(expected) {
  const versions = current();
  for (const [file, v] of Object.entries(versions)) console.log(`${file.padEnd(28)} ${v}`);
  const distinct = new Set(Object.values(versions));
  if (distinct.size !== 1) die("versions differ between files");
  const [v] = distinct;
  if (expected && v !== expected) die(`version is ${v}, expected ${expected}`);
  console.log(`OK: ${v}`);
}

function bump(next) {
  if (!SEMVER.test(next)) die(`"${next}" is not a valid semantic version (e.g. 1.2.0)`);

  // Cargo.toml
  const toml = read("Cargo.toml");
  const m = cargoVersionMatch(toml);
  if (!m) die("Cargo.toml has no [workspace.package] version");
  writeFileSync(p("Cargo.toml"), toml.slice(0, m.start) + `version = "${next}"` + toml.slice(m.end));
  console.log(`Cargo.toml                   ${m.version} -> ${next}`);

  // Cargo.lock (so the first build does not show a spurious diff)
  if (existsSync(p("Cargo.lock"))) {
    const names = WORKSPACE_CRATES.map((n) => n.replace(/[-]/g, "\\-")).join("|");
    const re = new RegExp(`(\\[\\[package\\]\\]\\nname = "(?:${names})"\\nversion = ")[^"]*(")`, "g");
    const lock = read("Cargo.lock");
    const updated = lock.replace(re, `$1${next}$2`);
    if (updated !== lock) {
      writeFileSync(p("Cargo.lock"), updated);
      console.log(`Cargo.lock                   workspace crates -> ${next}`);
    }
  }

  // package.json
  const pkg = JSON.parse(read("package.json"));
  const prev = pkg.version;
  pkg.version = next;
  writeJson("package.json", pkg);
  console.log(`package.json                 ${prev} -> ${next}`);

  // package-lock.json
  if (existsSync(p("package-lock.json"))) {
    const lock = JSON.parse(read("package-lock.json"));
    lock.version = next;
    if (lock.packages && lock.packages[""]) lock.packages[""].version = next;
    writeJson("package-lock.json", lock);
    console.log(`package-lock.json            -> ${next}`);
  }

  // tauri.conf.json
  const confPath = "src-tauri/tauri.conf.json";
  if (existsSync(p(confPath))) {
    const conf = JSON.parse(read(confPath));
    if (typeof conf.version === "string") {
      const before = conf.version;
      conf.version = next;
      writeJson(confPath, conf);
      console.log(`${confPath}   ${before} -> ${next}`);
    } else {
      console.log(`${confPath}   (no "version" key — Tauri uses the Cargo version)`);
    }
  }

  console.log(`\nNext: update CHANGELOG.md, commit "release: v${next}", then`);
  console.log(`      git tag v${next} && git push origin v${next}`);
}

const args = process.argv.slice(2);
if (args[0] === "--check") {
  check(args[1]);
} else if (args.length === 1 && !args[0].startsWith("-")) {
  bump(args[0].replace(/^v/, ""));
} else {
  console.log("Usage: node scripts/bump-version.mjs <version> | --check [version]");
  process.exit(args.length === 0 || args[0] === "--help" || args[0] === "-h" ? 0 : 1);
}
