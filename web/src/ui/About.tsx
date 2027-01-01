// SPDX-License-Identifier: AGPL-3.0-only
// New file in smartMaterialGenerator (not part of upstream filaSim).

// About: origin, license, warranty, source and privacy (the "Appropriate Legal
// Notices" of AGPL-3.0 section 5d). Opened from the status strip.

import { useStore } from "../store";
import { APP_NAME, SITE_OPERATOR, SOURCE_URL, UPSTREAM_URL } from "../brand";
import { MMB, useMmbConfirm } from "./mmb";

function Ext({ href, children }: { href: string; children: string }) {
  return (
    <a href={href} target="_blank" rel="noopener noreferrer">
      {children}
    </a>
  );
}

export function AboutModal() {
  const open = useStore((s) => s.imprintOpen);
  const close = useStore((s) => s.openImprint);
  useMmbConfirm({ when: open, priority: MMB.dialog, label: "Close", run: () => close(false) });
  if (!open) return null;
  const base = import.meta.env.BASE_URL;
  return (
    <div className="modalback" onClick={() => close(false)}>
      <div className="modal imprint" onClick={(e) => e.stopPropagation()}>
        <div className="modalhead">
          <h2>About {APP_NAME}</h2>
          <button className="x" onClick={() => close(false)}>
            ×
          </button>
        </div>

        <h3>Origin</h3>
        <p>
          Version {__APP_VERSION__}, a modified version of <Ext href={UPSTREAM_URL}>filaSim</Ext> by
          Stefan Hermann (CNC Kitchen), changed since November 2026. CNC Kitchen does not make,
          review or support this version. “filaSim” is a trademark of CNC Kitchen.
        </p>
        <p>
          Copyright © 2026 Stefan Hermann (CNC Kitchen)
          <br />
          Changes: copyright © 2026–2027 the smartMaterialGenerator contributors
        </p>

        <h3>License</h3>
        <p>
          Free software under the <Ext href={`${base}LICENSE.txt`}>GNU AGPL-3.0</Ext>, version 3
          only. You may use, change and pass it on under the same license. It comes{" "}
          <b>without any warranty</b>, to the extent permitted by law (sections 15 and 16).
        </p>
        <p>
          Source code of this version: <Ext href={SOURCE_URL}>{SOURCE_URL.replace("https://", "")}</Ext>
          <br />
          Parts by others: <Ext href={`${base}THIRD-PARTY-LICENSES.txt`}>third-party licenses</Ext>
        </p>

        <h3>Your data</h3>
        <p>
          Models and results stay on this computer: all calculations run in the browser. Settings
          and projects are kept in the browser’s own storage. There are no cookies, no analytics and
          no tracking. If you switch on the AI assistant, the app talks to a program on this
          computer, and the assistant you connect receives the data it asks for.
        </p>

        <h3>Operator of this website</h3>
        {SITE_OPERATOR.length > 0 ? (
          <p>
            {SITE_OPERATOR.map((line) => (
              <span key={line}>
                {line}
                <br />
              </span>
            ))}
          </p>
        ) : (
          <p className="dim">
            None entered. This is normal when the app runs on your own computer. Whoever puts it on
            a public website must add their own details.
          </p>
        )}
      </div>
    </div>
  );
}
