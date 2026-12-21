// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Stefan Hermann (CNC Kitchen) <stefan@cnckitchen.com>

// Binary STL cantilever, 40 x 10 x 10 mm. Each quad is wound outwards.
function beam() {
  const bytes = new Uint8Array(84 + 12 * 50);
  const view = new DataView(bytes.buffer);
  view.setUint32(80, 12, true);
  let offset = 84;
  for (const face of [[0,4,6,2], [1,3,7,5], [0,1,5,4], [2,6,7,3], [0,2,3,1], [4,5,7,6]]) {
    for (const i of [1, 2]) {
      offset += 12;
      for (const v of [face[0], face[i], face[i + 1]]) {
        for (const x of [v & 1 ? 40 : 0, v & 2 ? 10 : 0, v & 4 ? 10 : 0]) {
          view.setFloat32(offset, x, true);
          offset += 4;
        }
      }
      offset += 2;
    }
  }
  return bytes;
}

async function run({ cells, threads, workflows, voxel }) {
  if (!crossOriginIsolated) throw Error("Shared memory requires cross-origin isolation");
  const { default: init, Model, initThreadPool } = await import("./filasim_wasm.js");
  const { memory } = await init();
  await initThreadPool(threads);
  const bytes = beam();
  const ms = {};
  function timed(name, fn) {
    const start = performance.now();
    const result = fn();
    ms[name] = +(performance.now() - start).toFixed(2);
    return result;
  }
  function prepare(target) {
    const model = timed("import", () => new Model(bytes, "beam.stl"));
    model.set_material(2400, 0.35, 1.24, 50, 35);
    model.set_resolution(target);
    const pos = model.positions();
    const end = x => {
      const indices = [];
      for (let i = 0; i < pos.length; i += 9) {
        if (pos[i] === x && pos[i+3] === x && pos[i+6] === x) indices.push(i / 9);
      }
      return Uint32Array.from(indices);
    };
    model.add_fixed(end(0));
    model.add_force(end(40), 0, 0, -40);
    return model;
  }
  // Warm up on another model to avoid a cached displacement in the timed solve.
  const warm = prepare(10000);
  warm.solve();
  warm.free();
  if (voxel) {
    const response = await fetch("/fixture.stl");
    if (!response.ok) throw Error("Failed to load " + voxel);
    const stl = new Uint8Array(await response.arrayBuffer());
    const mesh = timed("import", () => new Model(stl, voxel + ".stl"));
    try {
      mesh.set_resolution(cells);
      const grid = timed("voxel", () => JSON.parse(mesh.voxel_info()));
      if (!grid.solid) throw Error("Empty voxel grid");
      return { voxel, ms, solid: grid.solid, h: grid.h, wasmMiB: memory.buffer.byteLength / 1048576 };
    } finally {
      mesh.free();
    }
  }
  const m = prepare(cells);
  try {
    const grid = timed("voxel", () => JSON.parse(m.voxel_info()));
    if (!timed("check", () => JSON.parse(m.check())).ok) throw Error("Invalid constraints");
    const s = timed("solve", () => JSON.parse(m.solve()));
    const vm = timed("stress", () => m.result_field("vm"));
    const peak = vm.reduce((a, b) => Math.max(a, b), 0);
    if (!s.converged || !(s.maxDisplacement > 0) || !Number.isFinite(peak) || peak <= 0) {
      throw Error("Invalid solve or stress field");
    }
    const result = { solid: grid.solid, ms, iterations: s.iterations, residual: s.relResidual,
      maxU: s.maxDisplacement, peakVM: peak };
    if (workflows) {
      const modal = timed("modal", () => JSON.parse(m.modal_analysis(
        JSON.stringify({ numModes: 1, solid: true, free: false }), () => {})));
      result.hz = modal.modes[0].freqHz;
      const opt = timed("optimize", () => JSON.parse(m.optimize(JSON.stringify({
        budgetPct: 35, exponent: 1.5, coeff: 1, perimeters: 2, lineWidth: 0.45,
        smoothIters: 4, nBins: 3, floorPct: 10, capPct: 70, levelsPct: null,
        binary: false, solidPattern: null, goal: "budget",
      }), () => {})));
      result.massGrams = opt.massGrams;
      result.optIterations = opt.iterations;
      result.optConverged = opt.converged;
      if (!(result.hz > 0 && result.massGrams > 0)) throw Error("Invalid workflow output");
    }
    // Linear memory only grows. Includes warmup, allocator slack and thread stacks.
    result.wasmMiB = memory.buffer.byteLength / 1048576;
    return result;
  } finally {
    m.free();
  }
}

self.onmessage = async ({ data }) => {
  try {
    self.postMessage(await run(data));
  } catch (error) {
    self.postMessage({ error: String(error) });
  }
};
