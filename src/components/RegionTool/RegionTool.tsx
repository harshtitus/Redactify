/**
 * Draw Boxes (D-143): drag rectangles over a PDF page or an image; everything
 * under them is removed when the document is converted.
 *
 * The page picture holds the page's original content. It is requested only
 * while this dialog is open and is dropped from state before the dialog
 * reports back, so it does not outlive the drawing (TRD 7, 13.3 intent).
 * Boxes are fractions of the page, so zoom and screen size do not matter.
 */

import { useEffect, useId, useRef, useState } from "react";

import {
  clearManualRegions,
  regionFromDrag,
  renderPagePreview,
  setManualRegions,
  type PagePreview,
  type Point,
  type Region,
} from "../../services/regionService";
import { useModalBehaviour } from "../dialogs/useModalBehaviour";

/** Width asked of the backend for the picture; the surface scales it to fit. */
const PREVIEW_WIDTH_PX = 1000;

interface RegionToolProps {
  documentId: string;
  /** The number of boxes now held, or `null` when the user cancelled. */
  onClose: (count: number | null) => void;
}

function messageOf(thrown: unknown): string {
  if (thrown !== null && typeof thrown === "object" && "message" in thrown) {
    return String((thrown as { message: unknown }).message);
  }
  return "The page could not be shown.";
}

export function RegionTool({ documentId, onClose }: RegionToolProps): JSX.Element {
  const titleId = useId();
  const surfaceRef = useRef<HTMLDivElement>(null);
  const [page, setPage] = useState(1);
  const [preview, setPreview] = useState<PagePreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [boxes, setBoxes] = useState<Region[]>([]);
  const [drag, setDrag] = useState<{ start: Point; current: Point } | null>(null);
  const [saving, setSaving] = useState(false);

  const cancel = () => {
    setPreview(null);
    onClose(null);
  };
  const modal = useModalBehaviour(cancel);

  useEffect(() => {
    let current = true;
    setPreview(null);
    setError(null);
    renderPagePreview(documentId, page, PREVIEW_WIDTH_PX).then(
      (result) => {
        if (current) setPreview(result);
      },
      (thrown: unknown) => {
        if (current) setError(messageOf(thrown));
      },
    );
    return () => {
      current = false;
    };
  }, [documentId, page]);

  const pointOf = (event: { clientX: number; clientY: number }): Point => {
    const rect = surfaceRef.current?.getBoundingClientRect();
    return { x: event.clientX - (rect?.left ?? 0), y: event.clientY - (rect?.top ?? 0) };
  };

  const finish = (end: Point) => {
    if (drag === null) return;
    const rect = surfaceRef.current?.getBoundingClientRect();
    setDrag(null);
    if (rect === undefined) return;
    const box = regionFromDrag(drag.start, end, { width: rect.width, height: rect.height });
    if (box !== null) setBoxes((held) => [...held, { page, ...box }]);
  };

  const apply = async () => {
    setSaving(true);
    try {
      if (boxes.length === 0) await clearManualRegions(documentId);
      else await setManualRegions(documentId, boxes);
      setPreview(null);
      onClose(boxes.length);
    } catch (thrown) {
      setError(messageOf(thrown));
    } finally {
      setSaving(false);
    }
  };

  const pageCount = preview?.page_count ?? page;
  const onThisPage = boxes.filter((box) => box.page === page);

  return (
    <div className="dialog-backdrop" role="presentation">
      <div
        className="dialog dialog--wide region-tool"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        ref={modal.ref}
        tabIndex={-1}
        onKeyDown={modal.onKeyDown}
      >
        <div className="dialog__header" id={titleId}>
          Draw Boxes
        </div>
        <div className="dialog__body">
          <p>
            Drag on the page to draw a box. Everything under a box is removed from the converted
            file, not only covered. Boxes work only with Irreversible Sanitisation.
          </p>

          {error !== null && (
            <div className="notice notice--error" role="alert">
              {error}
            </div>
          )}

          <div className="region-tool__bar">
            <button type="button" disabled={page <= 1} onClick={() => setPage(page - 1)}>
              Previous page
            </button>
            <span>
              Page {page} of {pageCount}
            </span>
            <button type="button" disabled={page >= pageCount} onClick={() => setPage(page + 1)}>
              Next page
            </button>
            <span className="region-tool__count">
              {boxes.length} {boxes.length === 1 ? "box" : "boxes"}
            </span>
            <button
              type="button"
              disabled={boxes.length === 0}
              onClick={() => setBoxes((held) => held.slice(0, -1))}
            >
              Undo last box
            </button>
            <button type="button" disabled={boxes.length === 0} onClick={() => setBoxes([])}>
              Clear boxes
            </button>
          </div>

          {preview === null && error === null && <p role="status">Loading page…</p>}
          {preview !== null && (
            <div
              className="region-tool__surface"
              data-testid="region-surface"
              ref={surfaceRef}
              onMouseDown={(event) => {
                event.preventDefault();
                const point = pointOf(event);
                setDrag({ start: point, current: point });
              }}
              onMouseMove={(event) => {
                if (drag !== null) setDrag({ ...drag, current: pointOf(event) });
              }}
              onMouseUp={(event) => finish(pointOf(event))}
              onMouseLeave={() => {
                if (drag !== null) finish(drag.current);
              }}
            >
              <img
                src={`data:image/png;base64,${preview.png_base64}`}
                alt={`Page ${preview.page} of ${preview.page_count}`}
                draggable={false}
              />
              {onThisPage.map((box, index) => (
                <div
                  key={index}
                  className="region-tool__box"
                  aria-hidden="true"
                  style={{
                    left: `${box.x * 100}%`,
                    top: `${box.y * 100}%`,
                    width: `${box.width * 100}%`,
                    height: `${box.height * 100}%`,
                  }}
                />
              ))}
              {drag !== null && (
                <div
                  className="region-tool__box region-tool__box--drawing"
                  aria-hidden="true"
                  style={{
                    left: Math.min(drag.start.x, drag.current.x),
                    top: Math.min(drag.start.y, drag.current.y),
                    width: Math.abs(drag.current.x - drag.start.x),
                    height: Math.abs(drag.current.y - drag.start.y),
                  }}
                />
              )}
            </div>
          )}

          {boxes.length > 0 && (
            <ul aria-label="Boxes" className="region-tool__list">
              {boxes.map((box, index) => (
                <li key={index}>
                  Box {index + 1}, page {box.page}
                </li>
              ))}
            </ul>
          )}

          <div className="dialog__footer">
            <button type="button" className="ghost" onClick={cancel}>
              Cancel
            </button>
            <button
              type="button"
              className="primary"
              disabled={saving}
              onClick={() => void apply()}
            >
              Apply boxes
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
