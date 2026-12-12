/**
 * Reference lists in the rules panel (TRD 1.4 sections 10.1 and 59.6; DEF-3,
 * D-115). A list is a file of known values redacted as literal rules under one
 * label, for the open document only. Nothing here ever holds a value.
 */

import { useEffect, useState } from "react";

import {
  clearReferenceList,
  importReferenceList,
  listReferenceLists,
  pickReferenceFile,
  type ReferenceListSummary,
} from "../../services/referenceService";
import { useDocumentStore } from "../../stores/documentStore";

export function ReferenceLists(): JSX.Element {
  const sourcePath = useDocumentStore((state) => state.sourcePath);
  const [lists, setLists] = useState<ReferenceListSummary[]>([]);
  const [label, setLabel] = useState("NAME");
  const [problem, setProblem] = useState<string | null>(null);

  // A new or closed document clears the backend's lists, so the view follows.
  useEffect(() => {
    setLists([]);
    setProblem(null);
    if (sourcePath === null) return;
    listReferenceLists()
      .then((found) => setLists(Array.isArray(found) ? found : []))
      .catch(() => setLists([]));
  }, [sourcePath]);

  const importOne = async (): Promise<void> => {
    setProblem(null);
    const path = await pickReferenceFile();
    if (path === null) return;
    try {
      const summary = await importReferenceList(path, label);
      setLists((current) => [...current.filter((list) => list.name !== summary.name), summary]);
    } catch (error) {
      setProblem((error as Error).message);
    }
  };

  const remove = async (name: string): Promise<void> => {
    try {
      const remaining = await clearReferenceList(name);
      setLists(Array.isArray(remaining) ? remaining : []);
    } catch (error) {
      setProblem((error as Error).message);
    }
  };

  return (
    <section className="reference-lists" aria-label="Reference lists">
      <div className="field-label">Reference lists</div>
      <p className="field__hint">
        A TXT file (one value per line) or CSV file (first column) of names or terms to redact in
        this document. Kept in memory for this document only; never saved.
      </p>
      <div className="output-row">
        <label className="visually-hidden" htmlFor="reference-label">
          Label for the list
        </label>
        <input
          id="reference-label"
          type="text"
          value={label}
          maxLength={32}
          onChange={(event) => setLabel(event.target.value)}
        />
        <button type="button" disabled={sourcePath === null} onClick={() => void importOne()}>
          Import list…
        </button>
      </div>
      {problem !== null && (
        <p className="field__hint" role="alert">
          {problem}
        </p>
      )}
      {lists.length > 0 && (
        <ul>
          {lists.map((list) => (
            <li key={list.name}>
              {list.name}: {list.count} value{list.count === 1 ? "" : "s"} as {list.label}{" "}
              <button
                type="button"
                className="ghost"
                aria-label={`Remove ${list.name}`}
                onClick={() => void remove(list.name)}
              >
                remove
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
