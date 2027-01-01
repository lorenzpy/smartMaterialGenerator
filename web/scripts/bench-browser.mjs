// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Stefan Hermann (CNC Kitchen) <stefan@cnckitchen.com>
// Modified since 2027-01-01 for smartMaterialGenerator, see NOTICE.md

// Headless Chromium, with the production threaded WASM module in a dedicated
// worker. Each sample has its own page, memory and Rayon pool.
import { chromium } from "playwright";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const { values } = parseArgs({ options: {
  threads: { type: "string", default: "8" },
  cells: { type: "string", default: "100000" },
  repeat: { type: "string", default: "1" },
  workflows: { type: "boolean" },
  voxel: { type: "string" },
  module: { type: "string" },
}});
function counts(input, min, max) {
  return input.split(",").map(Number).map(n => {
    if (!Number.isInteger(n) || n < min || n > max) throw Error("Invalid benchmark size " + input);
    return n;
  });
}
const threads = counts(values.threads, 1, 64);
const targets = counts(values.cells, 10000, 4000000);
const fixtures = new Map([["benchy", "3dbenchy.stl"], ["hook", "hook5 v3.stl"]]);
if (values.voxel !== undefined && (!fixtures.has(values.voxel) || values.workflows)) {
  throw Error("--voxel expects benchy or hook and cannot be combined with --workflows");
}
const repeat = Number(values.repeat);
if (!Number.isInteger(repeat) || repeat < 1 || repeat > 100) {
  throw Error("--repeat expects a single integer between 1 and 100");
}
const root = values.module ? resolve(values.module) : fileURLToPath(new URL("../public/wasm-mt", import.meta.url));

// Serve only the engine resources on an ephemeral loopback port.
const server = createServer(async (req, res) => {
  res.setHeader("Cross-Origin-Opener-Policy", "same-origin");
  res.setHeader("Cross-Origin-Embedder-Policy", "require-corp");
  try {
    if (req.url === "/") {
      res.setHeader("Content-Type", "text/html");
      return res.end("<!doctype html><title>smartMaterialGenerator benchmark</title>");
    }
    if (values.voxel && req.url === "/fixture.stl") {
      res.setHeader("Content-Type", "application/octet-stream");
      return res.end(await readFile(new URL("../../" + fixtures.get(values.voxel), import.meta.url)));
    }
    res.setHeader("Content-Type", req.url.endsWith(".wasm") ? "application/wasm" : "text/javascript");
    if (req.url === "/worker.js") return res.end(await readFile(new URL("./bench.worker.mjs", import.meta.url)));
    if (!/^\/(filasim_wasm(\.js|_bg\.wasm)|snippets\/[\w-]+\/src\/workerHelpers\.no-bundler\.js)$/.test(req.url)) {
      return res.writeHead(404).end();
    }
    res.end(await readFile(resolve(root, req.url.slice(1))));
  } catch {
    res.writeHead(404).end();
  }
});

await new Promise((ok, fail) => server.once("error", fail).listen(0, "127.0.0.1", ok));
let browser;
try {
  browser = await chromium.launch({ headless: true });
  for (const cells of targets) {
    for (let trial = 1; trial <= repeat; trial++) {
      for (const n of threads) {
        const page = await browser.newPage();
        try {
          await page.goto("http://127.0.0.1:" + server.address().port);
          const result = await page.evaluate(options => new Promise((ok, fail) => {
            const worker = new Worker("/worker.js", { type: "module" });
            const timer = setTimeout(() => fail(Error("Benchmark timeout")), 1800000);
            worker.onerror = event => fail(Error(event.message));
            worker.onmessage = ({ data }) => {
              clearTimeout(timer);
              if (data.error) fail(Error(data.error));
              else ok(data);
            };
            worker.postMessage(options);
          }), { cells, threads: n, workflows: !!values.workflows, voxel: values.voxel });
          console.log(JSON.stringify({ chromium: browser.version(), trial, cells, threads: n, ...result }));
        } finally {
          await page.close();
        }
      }
    }
  }
} finally {
  await browser?.close();
  server.close();
}
