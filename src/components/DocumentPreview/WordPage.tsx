/**
 * A Word document drawn as pages (D-150). A close likeness: fonts, page
 * breaks and headers can differ from Word's own print preview.
 */

import { useEffect, useRef, useState } from "react";
import { renderAsync } from "docx-preview";

interface Props {
  base64: string;
  zoom: number;
}

export function WordPage({ base64, zoom }: Props): JSX.Element {
  const host = useRef<HTMLDivElement>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    const element = host.current;
    if (element === null) return;
    let wanted = true;
    setProblem(null);
    const bytes = Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));
    renderAsync(bytes, element, undefined, {
      inWrapper: true,
      ignoreLastRenderedPageBreak: false,
      // Pictures as data: URLs, which the app's security policy allows.
      useBase64URL: true,
      // An embedded font would need `data:` fonts, which the policy refuses.
      ignoreFonts: true,
    }).then(
      () => {
        // The preview is offline: a link in the document must not go anywhere.
        if (!wanted) return;
        element.querySelectorAll("[href]").forEach((link) => link.removeAttribute("href"));
        // F57: embedded HTML (altChunk) gets no script, origin or top
        // navigation; setting srcdoc again reloads it under the sandbox.
        element.querySelectorAll("iframe").forEach((frame) => {
          const html = frame.srcdoc;
          frame.setAttribute("sandbox", "");
          frame.srcdoc = html;
        });
      },
      () => {
        if (wanted) setProblem("This Word document could not be drawn.");
      },
    );
    return () => {
      wanted = false;
      element.replaceChildren();
    };
  }, [base64]);

  return (
    <div className="word-page">
      {problem !== null && <p role="alert">{problem}</p>}
      <div ref={host} style={{ zoom }} data-testid="word-page" />
    </div>
  );
}
