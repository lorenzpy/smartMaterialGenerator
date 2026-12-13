// SPDX-License-Identifier: AGPL-3.0-only
// Real app + real MCP server: the whole pipeline through one run_pipeline call.
// Usage: [OPT=1] node scripts/e2e-pipeline.mjs <appUrl> <model.step> <case.sdz> [outDir]
import { chromium } from "playwright";
import { Client } from "../../mcp/node_modules/@modelcontextprotocol/sdk/dist/esm/client/index.js";
import { StdioClientTransport } from "../../mcp/node_modules/@modelcontextprotocol/sdk/dist/esm/client/stdio.js";
import { mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
const [url, modelPath, casePath, out = "/tmp/e2e-pipeline"] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const PORT = 18777;
const client = new Client({ name: "e2e", version: "0" });
const transport = new StdioClientTransport({
  command: process.execPath,
  args: [fileURLToPath(new URL("../../mcp/server.mjs", import.meta.url))],
  env: { ...process.env, FILASIM_PORT: String(PORT), FILASIM_EXPORT_DIR: `${out}/exports` },
  stderr: "pipe",
});
await client.connect(transport);
const browser = await chromium.launch({ executablePath: process.env.CHROME ?? "/opt/pw-browsers/chromium", args: ["--no-sandbox", "--use-gl=swiftshader", "--enable-unsafe-swiftshader"] });
const page = await (await browser.newContext({ viewport: { width: 1500, height: 950 } })).newPage();
const logs = [];
page.on("console", (m) => logs.push(`[${m.type()}] ${m.text()}`));
await page.goto(`${url}?agent=${PORT}`, { waitUntil: "load" });
await page.waitForTimeout(8000);
const dismiss = async () => { if (await page.locator("button.consent").count()) await page.locator("button.consent").click().catch(() => {}); };
await dismiss(); await page.waitForTimeout(12000); await dismiss();
for (let i = 0; i < 20; i++) { const r = await client.callTool({ name: "get_model", arguments: {} }); if (!r.isError) break; await page.waitForTimeout(1000); }

const t0 = Date.now();
const progress = [];
const args = {
  modelPath, loadCasePath: casePath,
  analysis: { asPrinted: true, infillPct: 30 },
  exports: process.env.OPT ? ["project", "slicer_3mf"] : ["project", "project_with_results"],
  name: "klammer",
  ...(process.env.OPT ? { optimize: { budgetPct: 30 } } : {}),
};
const r = await client.callTool({ name: "run_pipeline", arguments: args }, undefined, {
  onprogress: (p) => { if (!progress.length || progress.at(-1) !== p.message) progress.push(p.message); },
  timeout: 3 * 3600 * 1000, resetTimeoutOnProgress: true,
});
const res = JSON.parse(r.content[0].text);
console.log("isError:", !!r.isError, "ok:", res.ok, "wall s:", ((Date.now() - t0) / 1000).toFixed(1));
console.log("steps:", res.steps.map((s) => `${s.step}:${s.ok ? "ok" : "FAIL " + s.error}`).join(" | "));
if (res.error) console.log("error:", res.error);
console.log("model:", JSON.stringify(res.model).slice(0, 200));
console.log("loadCase:", JSON.stringify(res.loadCase?.loadCase));
console.log("loads:", JSON.stringify(res.loads?.map((l) => `${l.name}/${l.kind}`)));
console.log("setup:", JSON.stringify(res.setup));
if (res.analysis) {
  const a = res.analysis;
  console.log("analysis solver:", JSON.stringify(a.solver), "maxDisp", a.maxDisplacementMm, "compliance", a.complianceNmm);
  for (const l of a.summary) console.log("  ", l);
  console.log("  equilibrium:", JSON.stringify(a.equilibrium));
  console.log("  reactions:", JSON.stringify(a.reactions));
}
if (res.optimization) {
  const o = res.optimization;
  console.log("optimization:", JSON.stringify({ ...o, stiffness: undefined, note: undefined }));
  for (const l of o.stiffness.summary ?? []) console.log("  ", l);
}
console.log("files:", JSON.stringify(res.files), "report:", res.reportPath);
console.log("progress messages:", progress.length, "| last:", progress.at(-1));
console.log(logs.filter((l) => /error|panic/i.test(l)).slice(0, 5).join("\n"));
await browser.close();
await client.close();
