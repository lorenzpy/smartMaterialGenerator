// End-to-end test of the MCP server with a fake app: real MCP client over stdio,
// real WebSocket to the bridge. Run: node test/bridge.test.mjs
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
import WebSocket from "ws";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";

const PORT = 18765;
const transport = new StdioClientTransport({
  command: process.execPath,
  args: [fileURLToPath(new URL("../server.mjs", import.meta.url))],
  env: { ...process.env, FILASIM_PORT: String(PORT), FILASIM_TIMEOUT_MS: "2000" },
  stderr: "pipe",
});
const client = new Client({ name: "test", version: "0" });
await client.connect(transport);

const text = (r) => r.content[0].text;
const tools = (await client.listTools()).tools.map((t) => t.name).sort();
assert.deepEqual(tools, ["add_force", "add_moment", "add_pressure", "add_support", "check_setup", "clear_loads", "get_model", "list_faces", "list_loads", "remove_load"]);

// 1) no app connected -> clear, actionable error
let r = await client.callTool({ name: "get_model", arguments: {} });
assert.equal(r.isError, true);
assert.match(text(r), /not connected/);

// 2) fake app
const calls = [];
const ws = new WebSocket(`ws://127.0.0.1:${PORT}`);
await new Promise((res, rej) => { ws.on("open", res); ws.on("error", rej); });
ws.send(JSON.stringify({ hello: "filasim" }));
ws.on("message", (raw) => {
  const m = JSON.parse(String(raw));
  calls.push(m);
  if (m.method === "add_load" && m.params.kind === "force" && m.params.magnitudeN === 999)
    return ws.send(JSON.stringify({ id: m.id, error: "Unknown face id(s): 77 (see list_faces)." }));
  if (m.method === "check_setup") return; // never answers -> timeout path
  ws.send(JSON.stringify({ id: m.id, result: { echo: m.method, params: m.params } }));
});
await new Promise((r) => setTimeout(r, 200));

r = await client.callTool({ name: "get_model", arguments: {} });
assert.equal(JSON.parse(text(r)).echo, "get_model");

r = await client.callTool({ name: "add_support", arguments: { faces: [3], kind: "fixed" } });
assert.deepEqual(JSON.parse(text(r)).params, { faces: [3], kind: "fixed" });

r = await client.callTool({ name: "add_force", arguments: { faces: [5], direction: "into_surface", magnitudeN: 50 } });
assert.deepEqual(JSON.parse(text(r)).params, { faces: [5], direction: "into_surface", magnitudeN: 50, kind: "force" });

r = await client.callTool({ name: "add_pressure", arguments: { faces: [5], pressureMpa: 0.2 } });
assert.equal(JSON.parse(text(r)).params.kind, "pressure");

r = await client.callTool({ name: "add_moment", arguments: { faces: [5], momentNmm: [0, 0, 1000] } });
assert.equal(JSON.parse(text(r)).params.kind, "moment");

// 3) schema validation happens before anything reaches the app
const before = calls.length;
r = await client.callTool({ name: "add_force", arguments: { faces: [], magnitudeN: 5 } }).catch((e) => ({ isError: true, content: [{ text: String(e) }] }));
assert.equal(r.isError, true);
r = await client.callTool({ name: "add_pressure", arguments: { faces: [1], pressureMpa: 0 } }).catch((e) => ({ isError: true, content: [{ text: String(e) }] }));
assert.equal(r.isError, true);
assert.equal(calls.length, before, "invalid input must not reach the app");

// 4) app-side error is passed on
r = await client.callTool({ name: "add_force", arguments: { faces: [77], direction: [0, 0, -1], magnitudeN: 999 } });
assert.equal(r.isError, true);
assert.match(text(r), /Unknown face id/);

// 5) timeout
r = await client.callTool({ name: "check_setup", arguments: {} });
assert.equal(r.isError, true);
assert.match(text(r), /did not answer/);

// 6) browser origin from a foreign site is refused
const evil = new WebSocket(`ws://127.0.0.1:${PORT}`, { origin: "https://evil.example" });
const refused = await new Promise((res) => { evil.on("open", () => res(false)); evil.on("error", () => res(true)); evil.on("unexpected-response", () => res(true)); });
assert.equal(refused, true, "foreign origin must be rejected");

ws.close();
await client.close();
console.log("mcp bridge test: ok");
