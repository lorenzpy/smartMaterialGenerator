// SPDX-License-Identifier: AGPL-3.0-only
// Local bridge between the app and the smartMaterialGenerator MCP server (/mcp): the server
// listens on ws://127.0.0.1:<port>, the app connects OUT to it — only when the
// user switched "AI assistant" on, and only to the loopback address. The
// assistant then calls a fixed set of load/support tools; nothing else in the
// app is reachable through this channel.
import {
  agentAddBc,
  agentCheckSetup,
  agentClearBcs,
  agentExport,
  agentFaces,
  agentImportFiles,
  agentListBcs,
  agentModelInfo,
  agentRemoveBc,
  agentRunAnalysis,
  agentRunOptimization,
  agentListMaterials,
  agentSetPartMaterial,
  agentUpsertMaterial,
  agentRemoveMaterial,
  agentPrintSettings,
  agentMultiMaterial,
  agentRunMultiMaterial,
  agentViewport,
  agentStiffnessReport,
  useStore,
  type AgentBcSpec,
  type AgentExportKind,
  type AgentFace,
  type AgentViewportOpts,
} from "../store";

export type BridgeStatus = "off" | "connecting" | "connected";

const KEY = "filasim.agent";
let port = "";
let status: BridgeStatus = "off";
let socket: WebSocket | null = null;
let timer: number | undefined;
let lastEvent = "";
const listeners = new Set<() => void>();

const emit = () => listeners.forEach((l) => l());
const setStatus = (s: BridgeStatus, ev?: string) => {
  status = s;
  if (ev !== undefined) lastEvent = ev;
  snapshot = { status, port, lastEvent };
  emit();
};

export interface BridgeSnapshot {
  status: BridgeStatus;
  port: string;
  lastEvent: string;
}
let snapshot: BridgeSnapshot = { status, port, lastEvent };
export const bridgeSubscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};
export const bridgeSnapshot = () => snapshot;

const dist2 = (a: number[], b: number[]) => (a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2 + (a[2] - b[2]) ** 2;

interface FaceQuery {
  type?: string;
  minAreaMm2?: number;
  normalNear?: { direction: [number, number, number]; toleranceDeg?: number };
  near?: { point: [number, number, number]; radiusMm: number };
  limit?: number;
}

function queryFaces(q: FaceQuery): { total: number; faces: AgentFace[] } {
  let faces = agentFaces();
  if (q.type) faces = faces.filter((f) => f.type === q.type);
  if (typeof q.minAreaMm2 === "number") faces = faces.filter((f) => f.areaMm2 >= q.minAreaMm2!);
  if (q.normalNear) {
    const d = q.normalNear.direction;
    const l = Math.hypot(d[0], d[1], d[2]) || 1;
    const cosTol = Math.cos(((q.normalNear.toleranceDeg ?? 15) * Math.PI) / 180);
    faces = faces.filter((f) => (f.normal[0] * d[0] + f.normal[1] * d[1] + f.normal[2] * d[2]) / l >= cosTol);
  }
  if (q.near) {
    const r2 = q.near.radiusMm ** 2;
    faces = faces.filter((f) => dist2(f.centroid, q.near!.point) <= r2);
  }
  const total = faces.length;
  const limit = Math.max(1, Math.min(500, q.limit ?? 100));
  // Biggest faces first: those are almost always the ones a load case refers to.
  faces = [...faces].sort((a, b) => b.areaMm2 - a.areaMm2).slice(0, limit);
  return { total, faces };
}

async function handle(method: string, params: Record<string, unknown>): Promise<unknown> {
  switch (method) {
    case "get_model":
      return agentModelInfo();
    case "list_faces":
      return queryFaces(params as FaceQuery);
    case "list_loads":
      return agentListBcs();
    case "add_load":
      return agentAddBc(params as unknown as AgentBcSpec);
    case "remove_load":
      return agentRemoveBc(String(params.id ?? ""));
    case "clear_loads":
      return agentClearBcs();
    case "check_setup":
      return agentCheckSetup();
    case "import_files":
      return agentImportFiles(params.files as { name: string; dataBase64: string }[]);
    case "run_analysis":
      return agentRunAnalysis(params as { asPrinted?: boolean; infillPct?: number });
    case "run_optimization":
      return agentRunOptimization(params as { budgetPct?: number; mode?: "graded" | "binary" | "solid" });
    case "list_materials":
      return agentListMaterials();
    case "set_part_material":
      return agentSetPartMaterial(String(params.name ?? ""));
    case "upsert_material":
      return agentUpsertMaterial(params as unknown as Parameters<typeof agentUpsertMaterial>[0]);
    case "remove_material":
      return agentRemoveMaterial(String(params.name ?? ""));
    case "print_settings":
      return agentPrintSettings(Object.keys(params).length ? (params as Parameters<typeof agentPrintSettings>[0]) : undefined);
    case "multi_material":
      return agentMultiMaterial(Object.keys(params).length ? (params as Parameters<typeof agentMultiMaterial>[0]) : undefined);
    case "run_multi_material":
      return agentRunMultiMaterial();
    case "get_viewport":
      return agentViewport(params as AgentViewportOpts);
    case "get_results":
      return agentStiffnessReport();
    case "export":
      return agentExport(params.kind as AgentExportKind);
    default:
      throw new Error(`Unknown method "${method}".`);
  }
}

function connect() {
  if (!port) return;
  setStatus("connecting");
  let ws: WebSocket;
  try {
    ws = new WebSocket(`ws://127.0.0.1:${port}`);
  } catch (e) {
    setStatus("connecting", `cannot open: ${(e as Error).message}`);
    schedule();
    return;
  }
  socket = ws;
  ws.onopen = () => {
    ws.send(JSON.stringify({ hello: "smartmaterialgenerator" }));
    setStatus("connected", "connected");
  };
  ws.onmessage = async (ev) => {
    let msg: { id?: number; method?: string; params?: Record<string, unknown> };
    try {
      msg = JSON.parse(String(ev.data));
    } catch {
      return;
    }
    if (typeof msg.id !== "number" || typeof msg.method !== "string") return;
    // Long calls (import, solve, optimize, export) report what the app is
    // doing every few seconds, so the assistant can show progress and the
    // client does not time the call out.
    const id = msg.id;
    const beat = window.setInterval(() => {
      const stt = useStore.getState();
      const mmp = stt.mmRun.running ? stt.mmRun.progress : null;
      const busy = stt.busy || (stt.mmRun.running ? `Multi-material optimization${mmp ? `: iteration ${mmp.iteration}` : ""}` : "");
      if (busy && ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ id, progress: busy }));
    }, 4000);
    try {
      const result = await handle(msg.method, msg.params ?? {});
      window.clearInterval(beat);
      ws.send(JSON.stringify({ id: msg.id, result }));
      if (msg.method === "add_load" || msg.method === "remove_load" || msg.method === "clear_loads")
        setStatus("connected", `last: ${msg.method}`);
    } catch (e) {
      window.clearInterval(beat);
      ws.send(JSON.stringify({ id: msg.id, error: (e as Error).message }));
    }
  };
  ws.onclose = () => {
    if (socket === ws) socket = null;
    if (port) {
      setStatus("connecting", "server not reachable — retrying");
      schedule();
    }
  };
  ws.onerror = () => {
    /* onclose follows */
  };
}

function schedule() {
  window.clearTimeout(timer);
  timer = window.setTimeout(() => {
    if (port && !socket) connect();
  }, 3000);
}

/** Turn the bridge on for `p` (a port number) or off (empty string). */
export function bridgeSet(p: string) {
  const clean = /^\d{2,5}$/.test(p.trim()) ? p.trim() : "";
  window.clearTimeout(timer);
  socket?.close();
  socket = null;
  port = clean;
  try {
    if (clean) localStorage.setItem(KEY, clean);
    else localStorage.removeItem(KEY);
  } catch {
    /* storage may be blocked */
  }
  if (clean) connect();
  else setStatus("off", "");
}

/** Called once at startup: `?agent=<port>` in the URL, or the remembered port. */
export function bridgeInit() {
  let p = new URLSearchParams(location.search).get("agent") ?? "";
  if (!p) {
    try {
      p = localStorage.getItem(KEY) ?? "";
    } catch {
      p = "";
    }
  }
  if (p) bridgeSet(p);
}
