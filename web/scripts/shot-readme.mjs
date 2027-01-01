// SPDX-License-Identifier: AGPL-3.0-only
// New file in smartMaterialGenerator (not part of upstream filaSim).
// Takes the picture for the README: the sample part after one analysis.
// Usage: (dev server on :5173)  node scripts/shot-readme.mjs [file.png]
import { chromium } from "playwright";
const browser = await chromium.launch({
  executablePath: process.env.CHROME ?? "/opt/pw-browsers/chromium",
  args: ["--no-sandbox", "--use-gl=swiftshader", "--enable-unsafe-swiftshader"],
});
const ctx = await browser.newContext({ viewport: { width: 1800, height: 1000 }, deviceScaleFactor: 2 });
const page = await ctx.newPage();
await page.goto(process.env.URL ?? "http://localhost:5173/");
await page.locator("button.consent").click();
await page.getByText("Sample part loaded").waitFor({ timeout: 30000 });
await page.locator("button.station").filter({ hasText: /Analyze/i }).first().click();
await page.getByRole("button", { name: /^Solve once/ }).click();
await page.getByText(/^Max deflection/).first().waitFor({ timeout: 120000 });
await page.locator("footer.strip", { hasText: "READY" }).waitFor({ timeout: 120000 }); // safety factors follow the solve
await page.waitForTimeout(1500);
await page.screenshot({ path: process.argv[2] ?? "../docs/images/app.png" });
await browser.close();
