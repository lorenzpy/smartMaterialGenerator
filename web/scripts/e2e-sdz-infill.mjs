// SPDX-License-Identifier: AGPL-3.0-only
// Fusion .sdz + .step -> (automatic loads/supports) -> infill optimization, in the real app.
// Usage: (dev server on :5173)  node scripts/e2e-sdz-infill.mjs <file.sdz> <file.step> [outDir]
import { chromium } from "playwright";
import { mkdirSync } from "node:fs";

const [sdz, step, out = "/tmp/sdz-infill"] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/opt/pw-browsers/chromium",
  args: ["--no-sandbox", "--use-gl=swiftshader", "--enable-unsafe-swiftshader"],
});
const ctx = await browser.newContext({ viewport: { width: 1500, height: 950 } });
const page = await ctx.newPage();
const logs = [];
page.on("console", (m) => logs.push(`[${m.type()}] ${m.text()}`));
page.on("pageerror", (e) => logs.push(`[pageerror] ${e.message}`));
await page.goto(process.env.URL ?? "http://localhost:5173/", { waitUntil: "load" });
await page.locator("button.consent").click({ timeout: 60000 });
await page.waitForTimeout(12000);
const toast = async () => ((await page.locator(".toast").first().innerText().catch(() => "")) || "").replace(/\s+/g, " ");
await page.locator('input[type="file"][accept*=".sdz"]').first().setInputFiles([sdz, step]);
let t = "";
for (let i = 0; i < 240; i++) {
  t = await toast();
  if (/übernommen/.test(t)) break;
  await page.waitForTimeout(1000);
}
console.log("import notice:", t.slice(0, 500));
await page.screenshot({ path: `${out}/1-imported.png` });

const dismiss = async () => { if (await page.locator("button.consent").count()) await page.locator("button.consent").click().catch(() => {}); };
const station = async (label) => { await dismiss(); return page.locator("button.station").filter({ hasText: new RegExp(label, "i") }).first().click(); };
const station_old = (label) => page.locator("button.station").filter({ hasText: new RegExp(label, "i") }).first().click();
await station("Properties");
await page.waitForTimeout(800);
console.log("material line:", (await page.locator(".panel").first().innerText()).split("\n").filter((l) => /PLA|Fusion|MPa/i.test(l)).slice(0, 4).join(" | "));
await station("Optimize");
await page.waitForTimeout(1500);
await page.screenshot({ path: `${out}/2-optimize.png` });
const t0 = Date.now();
await page.locator("button.primary").filter({ hasText: /^Optimize (infill|shape)$/ }).click();
let result = "";
for (let i = 0; i < 1500; i++) {
  const txt = await page.locator(".panel").first().innerText();
  if (/stiffer|vs .*uniform|same stiffness/i.test(txt) && !/iteration \d+ of max/.test(txt)) { result = txt; break; }
  if (i % 30 === 0) console.log("progress:", (txt.match(/iteration \d+ of max \d+/) ?? [""])[0]);
  await page.waitForTimeout(1000);
}
console.log("optimize wall time s:", ((Date.now() - t0) / 1000).toFixed(1));
console.log(result.slice(0, 900) || "NO RESULT");
await page.waitForTimeout(1500);
await page.screenshot({ path: `${out}/3-result.png` });
console.log(logs.filter((l) => /error|panic|unreachable|engine:/i.test(l)).slice(0, 8).join("\n"));
await browser.close();
