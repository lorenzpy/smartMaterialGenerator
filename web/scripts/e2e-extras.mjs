// SPDX-License-Identifier: AGPL-3.0-only
// Real app + real MCP server: all load kinds, materials, print settings, multi-material for an assistant.
// Usage: node scripts/e2e-extras.mjs <appUrl> <model.step> <unused> <outDir>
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


const J = (r) => { if (r.isError) throw new Error(r.content[0].text); return JSON.parse(r.content.find((c) => c.type === "text").text); };
const T = async (label, name, args = {}) => { const r = await call(name, args); const ok = !r.isError; console.log(ok ? "OK  " : "ERR ", label, ok ? "" : r.content[0].text.slice(0, 200)); return ok ? JSON.parse(r.content.find((c) => c.type === "text").text) : null; };
await T("import", "import_model", { path: modelPath });
await call("clear_loads");
const fl = await T("faces", "list_faces", { type: "cylinder", limit: 20 });
console.log("cylinders:", fl.faces.map((f) => `${f.id}:r${f.radiusMm}`).join(" "));
const planes = await T("planes", "list_faces", { type: "plane", limit: 10 });
const cyl = fl.faces[0].id, cyl2 = fl.faces[1]?.id ?? cyl;
const plane = planes.faces[0].id, plane2 = planes.faces[1].id;
console.log(JSON.stringify(await T("cylindrical support", "add_cylindrical_support", { faces: [cyl], cylHeld: [true, false, true] })));
console.log(JSON.stringify(await T("bearing on a PLANE (must be rejected)", "add_bearing_load", { faces: [plane], direction: [0, 1, 0], magnitudeN: 10 })));
console.log(JSON.stringify(await T("bearing", "add_bearing_load", { faces: [cyl2], direction: [0, -1, 0], magnitudeN: 20 })));
console.log(JSON.stringify(await T("elastic", "add_elastic_support", { faces: [plane], stiffnessNPerMm3: 150 })));
console.log(JSON.stringify(await T("accel", "add_acceleration", { accelG: [0, 0, -3] })));
console.log(JSON.stringify(await T("mass", "add_point_mass", { faces: [plane2], massGrams: 40 })));
console.log(JSON.stringify(await T("elastic bad", "add_elastic_support", { faces: [plane2], stiffnessNPerMm3: -1 })).slice(0, 80));
console.log(JSON.stringify(await T("setup", "check_setup")));
console.log(JSON.stringify((await T("list_loads", "list_loads")).map?.((l) => `${l.name}|${l.kind}`) ?? "?"));
await shot("7-all-kinds", { view: "sheet", mode: "setup" });

const mats = await T("list_materials", "list_materials");
console.log("materials:", mats.materials.map((m) => m.name).join(" | "), "| part:", mats.partMaterial);
console.log(JSON.stringify(await T("upsert", "upsert_material", { name: "PA-CF (Test)", e0: 6000, nu: 0.35, density: 1.2, strength: 80, strengthZ: 32, yieldStrength: 70 })));
await T("upsert bad", "upsert_material", { name: "X", strength: 10, strengthZ: 50 });
await T("part material", "set_part_material", { name: "PA-CF (Test)" });
console.log(JSON.stringify(await T("print settings", "set_print_settings", { layerHeightMm: 0.12, topBottomLayers: 4, perimeters: 3 })));
await T("mm settings", "set_multi_material", { materials: ["TPU 95A (Testwert)"], maxPercent: { "TPU 95A (Testwert)": 40 }, cells: 1500, maxIterations: 40, keepMaterial: "PA-CF (Test)" });
console.log(JSON.stringify(await T("get mm", "get_multi_material")));
const a = await T("analysis", "run_analysis", { asPrinted: false });
const st = await T("stiffness", "get_stiffness");
console.log(JSON.stringify(st.summary ?? st).slice(0, 900));
const mm = await T("run_multi_material", "run_multi_material");
console.log(JSON.stringify(mm, null, 1).slice(0, 1500));
await shot("8-mm-result", { view: "iso", mode: "result" });
await T("unknown material", "set_multi_material", { materials: ["nope"] });
await T("single again", "set_multi_material", { materials: [] });
await T("run mm w/o mix (must fail)", "run_multi_material");
console.log(logs.filter((l) => /error|panic/i.test(l)).slice(0, 5).join("\n"));
await browser.close();
await client.close();
