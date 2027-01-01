// SPDX-License-Identifier: AGPL-3.0-only
// New file in smartMaterialGenerator (not part of upstream filaSim).
//
// Writes web/public/THIRD-PARTY-LICENSES.txt (license texts of everything built into the app and the
// native program) and web/public/LICENSE.txt. Stops at a license that has not been checked.
// Needs the npm packages (npm ci in web/) and Cargo. Usage: node scripts/third-party-licenses.mjs
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const web = path.join(root, "web");
const ALLOWED = ["MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "0BSD", "CC0-1.0", "MPL-2.0", "Unicode-3.0", "Unlicense", "AGPL-3.0-only"];
const TEXT = /^(licen[sc]e|copying|copyright|notice|unlicense)/i;

const textsIn = (dir) =>
  readdirSync(dir).filter((f) => TEXT.test(f)).sort().map((f) => readFileSync(path.join(dir, f), "utf8").replace(/\r\n/g, "\n").trim());

const parts = [];
// --- Rust: normal dependencies of the workspace, all features, all platforms
const meta = JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--all-features", "--locked"], { cwd: root, maxBuffer: 1 << 28 }));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const seen = new Set();
const walk = (id) => {
  if (seen.has(id)) return;
  seen.add(id);
  for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind === null)) walk(d.pkg);
};
meta.workspace_members.forEach(walk);
for (const p of meta.packages)
  if (seen.has(p.id) && p.source) parts.push({ name: p.name, version: p.version, license: p.license, url: p.repository, texts: textsIn(path.dirname(p.manifest_path)) });
// --- npm: everything that is not a development tool
const lock = JSON.parse(readFileSync(path.join(web, "package-lock.json"), "utf8"));
for (const [dir, p] of Object.entries(lock.packages)) {
  if (!dir || p.dev || dir.includes("@types/") || dir.endsWith("/csstype")) continue; // types vanish in the build
  const full = path.join(web, dir);
  const url = JSON.parse(readFileSync(path.join(full, "package.json"), "utf8")).repository;
  parts.push({ name: dir.replace(/^.*node_modules\//, ""), version: p.version, license: p.license, url: (url?.url ?? url ?? "").replace(/^git\+/, ""), texts: textsIn(full) });
}
// --- parts that lie in this repository
const fonts = path.join(web, "public/fonts");
for (const f of readdirSync(fonts).filter((f) => f.startsWith("OFL-"))) parts.push({ name: `font ${f.slice(4, -4)}`, version: "", license: "OFL-1.1", url: "", texts: [readFileSync(path.join(fonts, f), "utf8").trim()] });
const mit = parts.find((p) => p.name === "react").texts[0].replace(/^Copyright.*$/m, "Copyright (c) 2021 Guido Zuidhof");
parts.push({ name: "coi-serviceworker", version: "0.1.7 (changed)", license: "MIT", url: "https://github.com/gzuidhof/coi-serviceworker", texts: [mit] });

const ok = (expr) => expr.replace(/\//g, " OR ").replace(/[()]/g, "").split(/ OR /).some((alt) => alt.split(/ AND /).every((l) => ALLOWED.includes(l.trim())));
const bad = parts.filter((p) => p.license !== "OFL-1.1" && !(p.license && ok(p.license)));
if (bad.length) {
  console.error("License not checked yet:\n" + bad.map((p) => `  ${p.name} ${p.version}: ${p.license}`).join("\n"));
  process.exit(1);
}
parts.sort((a, b) => a.name.localeCompare(b.name, "en") || a.version.localeCompare(b.version));
const byText = new Map();
for (const p of parts) for (const t of p.texts) byText.set(t, [...(byText.get(t) ?? []), `${p.name} ${p.version}`.trim()]);
const line = "=".repeat(80);
const out = [
  "Third-party parts of smartMaterialGenerator",
  "",
  "smartMaterialGenerator is a modified version of filaSim by Stefan Hermann (CNC Kitchen),",
  "AGPL-3.0-only. It contains the following parts by others. Their license texts follow.",
  "",
  ...parts.map((p) => `- ${[p.name, p.version].filter(Boolean).join(" ")}: ${p.license}${p.url ? `, ${p.url}` : ""}`),
  ...[...byText].flatMap(([t, names]) => ["", line, names.join(", "), line, "", t]),
  "",
].join("\n");
writeFileSync(path.join(web, "public/THIRD-PARTY-LICENSES.txt"), out);
if (!existsSync(path.join(root, "LICENSE"))) throw new Error("LICENSE is missing");
copyFileSync(path.join(root, "LICENSE"), path.join(web, "public/LICENSE.txt"));
const none = parts.filter((p) => !p.texts.length).map((p) => `${p.name} ${p.version} (${p.license})`);
console.log(`${parts.length} parts, ${byText.size} texts${none.length ? `; without a text of their own: ${none.join(", ")}` : ""}`);
