// SPDX-License-Identifier: AGPL-3.0-only
// Real app + real MCP server: an MCP client places supports/loads on the sample part.
// Usage: node scripts/e2e-agent.mjs <appUrl> [outDir]
import { chromium } from "playwright";
import { Client } from "../../mcp/node_modules/@modelcontextprotocol/sdk/dist/esm/client/index.js";
import { StdioClientTransport } from "../../mcp/node_modules/@modelcontextprotocol/sdk/dist/esm/client/stdio.js";
import { mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
const [url, out = "/tmp/e2e-agent"] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const PORT = 18766;
const client = new Client({ name: "e2e", version: "0" });
await client.connect(new StdioClientTransport({
  command: process.execPath,
  args: [fileURLToPath(new URL("../../mcp/server.mjs", import.meta.url))],
  env: { ...process.env, FILASIM_PORT: String(PORT) },
  stderr: "pipe",
}));
const call = async (name, args = {}) => {
  const r = await client.callTool({ name, arguments: args });
  const t = r.content[0].text;
  return { error: !!r.isError, data: r.isError ? t : JSON.parse(t) };
};
let r = await call("get_model");
console.log("before app connects ->", r.error ? r.data.slice(0, 70) : "unexpected ok");

const browser = await chromium.launch({ executablePath: process.env.CHROME ?? "/opt/pw-browsers/chromium", args: ["--no-sandbox", "--use-gl=swiftshader", "--enable-unsafe-swiftshader"] });
const page = await (await browser.newContext({ viewport: { width: 1500, height: 950 } })).newPage();
const logs = [];
page.on("console", (m) => logs.push(`[${m.type()}] ${m.text()}`));
await page.goto(`${url}?agent=${PORT}`, { waitUntil: "load" });
await page.waitForTimeout(8000);
const dismiss = async () => { if (await page.locator("button.consent").count()) await page.locator("button.consent").click().catch(() => {}); };
await dismiss(); await page.waitForTimeout(12000); await dismiss();
for (let i = 0; i < 20; i++) { r = await call("get_model"); if (!r.error) break; await page.waitForTimeout(1000); }
console.log("get_model:", JSON.stringify(r.data).slice(0, 300));

r = await call("list_faces", { limit: 8 });
console.log("faces total", r.data.total);
for (const f of r.data.faces) console.log(" ", f.id, f.type, "area", f.areaMm2, "normal", f.normal, "centroid", f.centroid);
const faces = r.data.faces;
const bottom = (await call("list_faces", { normalNear: { direction: [0, 0, -1], toleranceDeg: 20 }, limit: 3 })).data.faces;
const top = (await call("list_faces", { normalNear: { direction: [0, 0, 1], toleranceDeg: 20 }, limit: 3 })).data.faces;
console.log("bottom candidates", bottom.map((f) => f.id), "top candidates", top.map((f) => f.id));

r = await call("add_support", { faces: [bottom[0].id], kind: "fixed", name: "Bottom clamp" });
console.log("add_support:", r.error ? r.data : JSON.stringify(r.data));
r = await call("add_force", { faces: [top[0].id], direction: "into_surface", magnitudeN: 40, name: "Top push" });
console.log("add_force:", r.error ? r.data : JSON.stringify(r.data));
r = await call("add_force", { faces: [999999], direction: [0, 0, -1], magnitudeN: 5 });
console.log("bad face ->", r.error, String(r.data).slice(0, 80));
r = await call("add_force", { faces: [top[0].id], direction: [0, 0, -1], magnitudeN: 0 }).catch((e) => ({ error: true, data: String(e) }));
console.log("zero magnitude ->", r.error);
r = await call("add_pressure", { faces: [top[0].id], pressureMpa: 0.05, name: "Pressure" });
console.log("add_pressure:", r.error ? r.data : JSON.stringify(r.data));
r = await call("add_moment", { faces: [top[0].id], momentNmm: [0, 0, 500] });
console.log("add_moment:", r.error ? r.data : JSON.stringify(r.data));
r = await call("check_setup");
console.log("check_setup:", JSON.stringify(r.data));
r = await call("list_loads");
console.log("list_loads:", JSON.stringify(r.data));
const inApp = await page.evaluate(() => window.__store.getState().bcs.map((b) => ({ id: b.id, kind: b.kind, name: b.name, tris: b.tris.length, force: b.force, pressure: b.pressure, moment: b.moment })));
console.log("app state:", JSON.stringify(inApp));
await page.waitForTimeout(1500);
await page.screenshot({ path: `${out}/with-loads.png` });
const id = r.data.find((l) => l.kind === "moment")?.id;
console.log("remove_load:", JSON.stringify((await call("remove_load", { id })).data));
console.log("remove_load unknown ->", (await call("remove_load", { id: "nope" })).error);
console.log("clear_loads:", JSON.stringify((await call("clear_loads")).data));
console.log("app bcs after clear:", await page.evaluate(() => window.__store.getState().bcs.length));
console.log(logs.filter((l) => /error|panic/i.test(l)).slice(0, 5).join("\n"));
await browser.close();
await client.close();
