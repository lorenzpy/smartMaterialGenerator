// SPDX-License-Identifier: AGPL-3.0-only
// Time one infill optimization of the startup sample in the real app.
// Usage: node scripts/e2e-opt-time.mjs <url> [outDir]
import { chromium } from "playwright";
import { mkdirSync } from "node:fs";
const [url, out = "/tmp/opt-time"] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/opt/pw-browsers/chromium",
  args: ["--no-sandbox", "--use-gl=swiftshader", "--enable-unsafe-swiftshader"],
});
const page = await (await browser.newContext({ viewport: { width: 1500, height: 950 } })).newPage();
const logs = [];
page.on("console", (m) => logs.push(`[${m.type()}] ${m.text()}`));
await page.goto(url, { waitUntil: "load" });
await page.waitForTimeout(8000);
const dismiss = async () => { if (await page.locator("button.consent").count()) await page.locator("button.consent").click().catch(() => {}); };
await dismiss();
await page.waitForTimeout(12000);
await dismiss();
console.log("crossOriginIsolated:", await page.evaluate(() => self.crossOriginIsolated), " cores:", await page.evaluate(() => navigator.hardwareConcurrency));
await page.locator("button.station").filter({ hasText: /Optimize/i }).first().click();
await page.waitForTimeout(1000);
for (const [env, label] of [["NOVERIFY", /Verify the printable design/], ["NOBASE", /Compare with uniform/], ["NOFAST", /Fast check solves/]]) {
  if (process.env[env]) await page.locator("label.rowcheck").filter({ hasText: label }).locator("input").uncheck();
}
const t0 = Date.now();
await page.locator("button.primary").filter({ hasText: /^Optimize (infill|shape)$/ }).click();
for (let i = 0; i < 120 && !(await page.locator(".progress").count()); i++) await page.waitForTimeout(500);
let lastIter = "";
let lastPhase = "";
const phases = [];
const PH = /Setting up|uniform reference|Pre-flight|safety-factor|Optimizing|Grouping|Thresholding|Verifying|uniform-infill|solid-material|Recovering|Extracting|Smoothing|Preparing/;
for (let i = 0; i < 6000 && (await page.locator(".progress").count()); i++) {
  lastIter = ((await page.locator(".progress").first().innerText().catch(() => "")) || lastIter);
  const body = await page.locator("body").innerText().catch(() => "");
  const m = body.split("\n").find((l) => PH.test(l) && l.length < 120);
  const key = (m ?? "").replace(/\d+/g, "#").trim();
  if (key && key !== lastPhase) { lastPhase = key; phases.push([((Date.now() - t0) / 1000).toFixed(1), (m ?? "").trim()]); }
  await page.waitForTimeout(500);
}
for (const [t, l] of phases) console.log("t=" + t + "s", l);
console.log("optimize wall time s:", ((Date.now() - t0) / 1000).toFixed(1), "| last progress:", lastIter.replace(/\s+/g, " ").slice(0, 80));
await page.waitForTimeout(2000);
console.log((await page.locator(".panel").first().innerText()).replace(/\s+/g, " ").slice(0, 600));
const bodyTxt = await page.locator("body").innerText().catch(() => "");
console.log((bodyTxt.match(/re-solve MGCG it:[^\n]*/) ?? ["(log line not visible)"])[0]);
await page.screenshot({ path: `${out}/result.png` });
console.log(logs.filter((l) => /engine:|error|panic/i.test(l)).slice(0, 6).join("\n"));
await browser.close();
