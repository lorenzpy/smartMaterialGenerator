// SPDX-License-Identifier: AGPL-3.0-only
// Multi-material fork: import a Fusion load case (.sdz) separately from the
// model — first the model (STEP), then the matching load case — with hints on
// what is missing, what matched and what was replaced.
import { useRef } from "react";
import { useShallow } from "zustand/shallow";
import { useStore } from "../store";

export function FusionLoadCase() {
  const s = useStore(
    useShallow((s) => ({
      model: s.model,
      isSample: s.isSample,
      fileName: s.fileName,
      hasStep: !!s.stepInfo?.faces,
      state: s.sdzState,
      loadFiles: s.loadFiles,
      applyAnyway: s.applySdzAnyway,
      discard: s.discardSdz,
    }))
  );
  const ref = useRef<HTMLInputElement>(null);
  const { state } = s;
  const modelReady = !!s.model && !s.isSample;
  const modelLine = !s.model || s.isSample
    ? { mark: "1", cls: "todo", text: "Modell: noch nicht geladen (STEP aus Fusion exportieren)" }
    : s.hasStep
      ? { mark: "✓", cls: "ok", text: `Modell: ${s.fileName} (STEP, Flächen verfügbar)` }
      : { mark: "!", cls: "warn", text: `Modell: ${s.fileName} ist keine STEP-Datei, Lastfälle aus Fusion lassen sich nicht zuordnen` };
  const caseLine =
    state.status === "applied"
      ? { mark: "✓", cls: "ok", text: `Lastfall „${state.study}“ angewendet` }
      : state.status === "mismatch"
        ? { mark: "!", cls: "warn", text: `Lastfall „${state.study}“ passt nicht (vollständig) zum Modell` }
        : state.status === "waiting" || state.status === "needs-step"
          ? { mark: "…", cls: "todo", text: `Lastfall „${state.study}“ wartet auf das Modell` }
          : state.status === "error"
            ? { mark: "!", cls: "warn", text: "Lastfall konnte nicht gelesen werden" }
            : { mark: "2", cls: "todo", text: "Lastfall: noch nicht geladen (.sdz aus Fusion)" };
  return (
    <div className="group fusioncase">
      <div className="g-label">
        <span>Lastfall aus Fusion (.sdz)</span>
      </div>
      <input
        ref={ref}
        type="file"
        accept=".sdz"
        hidden
        onChange={(e) => {
          const f = e.target.files?.[0];
          e.target.value = "";
          if (f) void s.loadFiles([f]);
        }}
      />
      <div className={`fc-line ${modelLine.cls}`}>
        <b>{modelLine.mark}</b> {modelLine.text}
      </div>
      <div className={`fc-line ${caseLine.cls}`}>
        <b>{caseLine.mark}</b> {caseLine.text}
      </div>
      {state.detail && <div className="dim small">{state.detail}</div>}
      <div className="toolrow">
        <button onClick={() => ref.current?.click()} title="Lastfall (.sdz) laden, auch wenn das Modell schon geladen ist">
          {state.status === "applied" ? "Anderen Lastfall laden…" : "Lastfall laden (.sdz)…"}
        </button>
        {state.status === "mismatch" && <button onClick={() => void s.applyAnyway()}>Trotzdem anwenden</button>}
        {(state.status === "waiting" || state.status === "needs-step" || state.status === "mismatch") && (
          <button onClick={() => s.discard()}>Verwerfen</button>
        )}
      </div>
      <div className="dim small">
        Reihenfolge: 1. Modell laden (STEP aus Fusion), 2. Lastfall (.sdz) laden. Beides gleichzeitig hineinziehen geht auch.
        Modell und Lastfall müssen vom selben Körper stammen. Ein neuer Lastfall ersetzt die vorhandenen Lager und Lasten,
        das Material der Studie wird nur in die Liste aufgenommen. {modelReady ? "" : "Das Beispielteil nimmt keinen Lastfall an."}
      </div>
    </div>
  );
}
