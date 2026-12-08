// SPDX-License-Identifier: AGPL-3.0-only
// Multi-material fork: let an AI assistant (via the local MCP server in /mcp)
// place supports and loads. Off by default; connects only to 127.0.0.1.
import { useState, useSyncExternalStore } from "react";
import { bridgeSet, bridgeSnapshot, bridgeSubscribe } from "../bridge/agentBridge";

export function AgentBridge() {
  const snap = useSyncExternalStore(bridgeSubscribe, bridgeSnapshot);
  const [port, setPort] = useState(snap.port || "8765");
  const on = snap.status !== "off";
  const line =
    snap.status === "connected"
      ? { cls: "ok", mark: "✓", text: "KI-Assistent verbunden" + (snap.lastEvent && snap.lastEvent !== "connected" ? ` (${snap.lastEvent})` : "") }
      : snap.status === "connecting"
        ? { cls: "todo", mark: "…", text: `Warte auf den MCP-Server auf Port ${snap.port}${snap.lastEvent ? ` – ${snap.lastEvent}` : ""}` }
        : null;
  return (
    <div className="group fusioncase">
      <div className="g-label">
        <span>KI-Assistent (MCP)</span>
      </div>
      <label className="rowcheck">
        <input
          type="checkbox"
          checked={on}
          onChange={(e) => bridgeSet(e.target.checked ? port : "")}
        />
        <span>KI darf Lager und Lasten setzen</span>
      </label>
      <div className="toolrow">
        <label className="small">
          Port{" "}
          <input
            type="text"
            inputMode="numeric"
            size={6}
            value={port}
            disabled={on}
            onChange={(e) => setPort(e.target.value.replace(/\D/g, "").slice(0, 5))}
          />
        </label>
      </div>
      {line && (
        <div className={`fc-line ${line.cls}`}>
          <b>{line.mark}</b> {line.text}
        </div>
      )}
      <div className="dim small">
        Startet man den MCP-Server aus dem Ordner <code>mcp</code> (siehe README dort), kann ein KI-Assistent die Flächen des
        Modells abfragen und Lager, Kräfte, Drücke und Momente setzen. Die App verbindet sich nur zu 127.0.0.1 und nur, wenn
        diese Option an ist. Die KI kann nichts anderes in der App bedienen.
      </div>
    </div>
  );
}
