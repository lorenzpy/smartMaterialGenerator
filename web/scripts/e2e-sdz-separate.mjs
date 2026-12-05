// SPDX-License-Identifier: AGPL-3.0-only
// Fusion import in two separate steps: first the model (STEP), then the load case (.sdz),
// with the hints of the import panel. Usage: (dev server on :5173)
//   node scripts/e2e-sdz-separate.mjs <file.sdz> <file.step> [outDir]
import { chromium } from "playwright";
import { mkdirSync } from "node:fs";

const [sdz, step, out = "/tmp/sdz-separate"] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/opt/pw-browsers/chromium",
  args: ["--no-sandbox", "--use-gl=swiftshader", "--enable-unsafe-swiftshader"],
});
const page = await (await browser.newContext({ viewport: { width: 1500, height: 950 }, serviceWorkers: "block" })).newPage();
await page.goto(process.env.URL ?? "http://localhost:5173/", { waitUntil: "load" });
await page.waitForTimeout(8000);
const dismiss = async () => { if (await page.locator("button.consent").count()) await page.locator("button.consent").click().catch(() => {}); };
await dismiss();
await page.waitForTimeout(6000);
const panel = async () => ((await page.locator(".fusioncase").first().innerText().catch(() => "(no panel)")) || "").replace(/\s+/g, " ");
const until = async (re, secs) => { for (let i = 0; i < secs; i++) { const t = await panel(); if (re.test(t)) return t; await page.waitForTimeout(1000); } return panel(); };

console.log("== 0: start (sample loaded) ==");
console.log((await panel()).slice(0, 400));
await dismiss();
await page.screenshot({ path: `${out}/0-start.png` });

console.log("\n== 1: .sdz FIRST (no matching model yet) ==");
await page.locator('.fusioncase input[type="file"]').first().setInputFiles([sdz]);
console.log((await until(/wartet|passt nicht/, 30)).slice(0, 600));
await page.screenshot({ path: `${out}/1-sdz-first.png` });

console.log("\n== 2: now the model (STEP) -> load case applies automatically ==");
await page.locator('input[type="file"][accept*=".step"]').first().setInputFiles([step]);
console.log((await until(/angewendet/, 150)).slice(0, 700));
await page.screenshot({ path: `${out}/2-applied.png` });

console.log("\n== 3: model loaded, load case separately AGAIN (replaces) ==");
await page.locator('.fusioncase input[type="file"]').first().setInputFiles([sdz]);
await page.waitForTimeout(6000);
console.log((await panel()).slice(0, 700));
await page.screenshot({ path: `${out}/3-again.png` });
await browser.close();
