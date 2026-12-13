// SPDX-License-Identifier: AGPL-3.0-only
// Real app + real MCP server: annotated viewport images for an assistant.
// Usage: node scripts/e2e-viewport.mjs <appUrl> <model.step> <case.sdz> <outDir>
import { chromium } from "playwright";
import { Client } from "../../mcp/node_modules/@modelcontextprotocol/sdk/dist/esm/client/index.js";
import { StdioClientTransport } from "../../mcp/node_modules/@modelcontextprotocol/sdk/dist/esm/client/stdio.js";
import { mkdirSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
const [url, modelPath, casePath, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const PORT = 18788;
const client = new Client({ name: "e2e", version: "0" });
await client.connect(new StdioClientTransport({
  command: process.execPath,
  args: [fileURLToPath(new URL("../../mcp/server.mjs", import.meta.url))],
  env: { ...process.env, FILASIM_PORT: String(PORT), FILASIM_EXPORT_DIR: `${out}/exports` },
  stderr: "pipe",
}));
const browser = await chromium.launch({ executablePath: process.env.CHROME ?? "/opt/pw-browsers/chromium", args: ["--no-sandbox", "--use-gl=swiftshader", "--enable-unsafe-swiftshader"] });
const page = await (await browser.newContext({ viewport: { width: 1500, height: 950 } })).newPage();
const logs = [];
page.on("console", (m) => logs.push(`[${m.type()}] ${m.text()}`));
await page.goto(`${url}?agent=${PORT}`, { waitUntil: "load" });
await page.waitForTimeout(8000);
const dismiss = async () => { if (await page.locator("button.consent").count()) await page.locator("button.consent").click().catch(() => {}); };
await dismiss(); await page.waitForTimeout(12000); await dismiss();
for (let i = 0; i < 20; i++) { const r = await client.callTool({ name: "get_model", arguments: {} }); if (!r.isError) break; await page.waitForTimeout(1000); }

const call = (name, args = {}) => client.callTool({ name, arguments: args }, undefined, { timeout: 3600000, resetTimeoutOnProgress: true });
const shot = async (label, args) => {
  const r = await call("get_viewport", args);
  if (r.isError) { console.log(label, "ERROR", r.content[0].text); return null; }
  const img = r.content.find((c) => c.type === "image");
  const meta = JSON.parse(r.content.find((c) => c.type === "text").text);
  const file = `${out}/${label}.${img.mimeType === "image/png" ? "png" : "jpg"}`;
  writeFileSync(file, Buffer.from(img.data, "base64"));
  console.log(label, "->", file, `${meta.image.width}x${meta.image.height}`, `${Math.round(img.data.length * 0.75 / 1024)} KB`, "| legend:", meta.legend, "| markers:", meta.markers.length, "| mm/px:", meta.views.map((v) => v.mmPerPixel).join(","), "| faceLabels:", meta.views.map((v) => v.faceLabels.length).join(","));
  return meta;
};

console.log("import:", (await call("import_model", { path: modelPath })).isError ? "FAIL" : "ok");
console.log("case:", (await call("import_load_case", { path: casePath })).isError ? "FAIL" : "ok");
const m0 = await shot("1-setup-iso", { view: "iso", mode: "setup" });
console.log(JSON.stringify(m0.markers.map((m) => `${m.n}:${m.name}/${m.kind}`)));
await shot("2-faces-top", { view: "top", mode: "setup", faceLabels: true });
await shot("3-sheet-setup", { view: "sheet", mode: "setup", faceLabels: true });
const ar = await call("run_analysis", { asPrinted: false });
console.log("analysis:", ar.isError ? "FAIL " + ar.content[0].text : "ok");
await shot("4-result-u", { view: "iso", field: "u" });
await shot("5-result-vm-sheet", { view: "sheet", field: "vm" });
await shot("6-current-png", { view: "current", format: "png", maxDim: 700 });
const bad = await call("get_viewport", { field: "nonsense" });
console.log("bad field ->", bad.isError, bad.content[0].text.slice(0, 80));
console.log(logs.filter((l) => /error|panic/i.test(l)).slice(0, 5).join("\n"));
await browser.close();
await client.close();
