/**
 * Document preview (PRD section 9.5, UI spec section 10).
 *
 * The centre column: the preview toolbar, the document statistics, the page
 * surface and the match summary.
 *
 * Original shows the document as it is: PDF and image pages as pictures, a
 * Word file with its layout, other formats as text with detected values shown
 * as •. Redacted shows what the export would write, built by the same
 * redaction into a private folder (D-150).
 *
 * The text is held in memory for the session only. Nothing here is written to
 * `localStorage`, `sessionStorage` or IndexedDB (PRD section 10.5).
 */

import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import { MatchSummary } from "../MatchSummary/MatchSummary";
import { MatchViewer } from "../MatchViewer/MatchViewer";
import { findInSegments } from "./previewSearch";
import {
  buildRedactedPreview,
  readOriginalDocx,
  renderRedactedPage,
  type RedactedPreview,
} from "../../services/documentService";
import { buildRedactionRequest } from "../../services/redactionRequest";
import { renderPagePreview, type PagePreview } from "../../services/regionService";
import { outputExtension } from "../../services/savePath";
import { WordPage } from "./WordPage";
import {
  PROPERTIES_LABEL,
  indexOfPageNumber,
  pageNumberOfSegment,
  pagedSegments,
  propertiesSegment,
} from "./previewPages";
import { useDocumentStore } from "../../stores/documentStore";
import { useRuleStore } from "../../stores/ruleStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { pageOf } from "../../types/redaction";
import { formatFileSize } from "../../types/document";

/** Zoom stops, as fractions. 1 is 100%. */
const MIN_ZOOM = 0.5;
const MAX_ZOOM = 3;
const ZOOM_STEP = 0.25;
/** Width the page view is rendered at; zoom scales the picture from there. */
const PAGE_VIEW_WIDTH_PX = 1400;

/**
 * A tag already written into a redacted document (TRD 1.4 sections 40.2 and
 * 56; DEV-24, D-105): the fixed tag, or `[<PREFIX>-<LABEL>-<NNNN>]` for the
 * job's prefix, the `RDT` default and the legacy `REDACTED` prefix.
 */
export function tagPattern(prefix: string, fixedTag: string): RegExp {
  const escape = (text: string): string => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const prefixes = [...new Set([prefix, "RDT", "REDACTED"].filter((value) => value !== ""))];
  const fixedInner = fixedTag.replace(/^\[|\]$/g, "");
  const alternatives = prefixes.map((value) => `${escape(value)}(?:-[A-Za-z0-9-]+-\\d{4,})?`);
  if (fixedInner !== "" && !prefixes.includes(fixedInner)) alternatives.push(escape(fixedInner));
  // An empty prefix writes the short `[<LABEL>-<NNNN>]` form.
  if (prefix === "") alternatives.push("[A-Za-z0-9-]+-\\d{4,}");
  return new RegExp(`\\[(?:${alternatives.join("|")})\\]`, "g");
}

function clampZoom(value: number): number {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, value));
}

/**
 * Split a segment's text into plain runs, search hits and tags.
 *
 * Ranges are collected first and then laid down left to right, skipping any
 * that would overlap a range already placed. A tag is never nested inside a
 * search hit or the other way round, so the output is always a flat sequence
 * and cannot produce invalid nesting.
 */
function renderContent(
  content: string,
  hits: Array<{ start: number; end: number; globalIndex: number }>,
  active: number,
  tags: RegExp,
): ReactNode[] {
  type Range = { start: number; end: number; kind: "hit" | "tag"; hitIndex: number };

  // `globalIndex`, not the position in this array: the caller passes only the
  // hits on this page, so a local index would compare against the wrong one.
  const ranges: Range[] = hits.map((hit) => ({
    start: hit.start,
    end: hit.end,
    kind: "hit" as const,
    hitIndex: hit.globalIndex,
  }));

  for (const match of content.matchAll(tags)) {
    if (match.index === undefined) continue;
    ranges.push({
      start: match.index,
      end: match.index + match[0].length,
      kind: "tag",
      hitIndex: -1,
    });
  }

  ranges.sort((a, b) => a.start - b.start || b.end - a.end);

  const placed: Range[] = [];
  let cursor = 0;
  for (const range of ranges) {
    if (range.start < cursor) continue;
    placed.push(range);
    cursor = range.end;
  }

  const nodes: ReactNode[] = [];
  let at = 0;
  placed.forEach((range, index) => {
    if (range.start > at) nodes.push(content.slice(at, range.start));
    const text = content.slice(range.start, range.end);
    if (range.kind === "tag") {
      nodes.push(
        <mark className="redacted-tag" key={`tag-${index}`}>
          {text}
        </mark>,
      );
    } else {
      const isActive = range.hitIndex === active;
      nodes.push(
        <mark className={`search-hit${isActive ? " search-hit--active" : ""}`} key={`hit-${index}`}>
          {text}
        </mark>,
      );
    }
    at = range.end;
  });
  if (at < content.length) nodes.push(content.slice(at));
  return nodes;
}

/** Wait after a change before rebuilding, so a run of changes builds once. */
export const REBUILD_DELAY_MS = 300;

interface Props {
  /** Changes whenever the drawn boxes are saved, so Redacted is rebuilt. */
  regionsVersion?: number;
}

export function DocumentPreview({ regionsVersion = 0 }: Props = {}): JSX.Element {
  const fileName = useDocumentStore((state) => state.fileName);
  const sourcePath = useDocumentStore((state) => state.sourcePath);
  const fileSize = useDocumentStore((state) => state.fileSize);
  const fileType = useDocumentStore((state) => state.fileType);
  const outputPath = useDocumentStore((state) => state.outputPath);
  const preview = useDocumentStore((state) => state.preview);
  const pick = useDocumentStore((state) => state.pick);
  const previewIsSource = useDocumentStore((state) => state.previewIsSource);
  const loadPreview = useDocumentStore((state) => state.loadPreview);

  const labelPrefix = useSettingsStore((state) => state.labelPrefix);
  const replacementTag = useSettingsStore((state) => state.replacementTag);
  const tags = useMemo(
    () => tagPattern(labelPrefix, replacementTag),
    [labelPrefix, replacementTag],
  );

  const matches = useRuleStore((state) => state.matches);
  const activeRules = useRuleStore((state) => state.activeRules);
  // Any setting can change what the export writes, so any change rebuilds.
  const settings = useSettingsStore((state) => state);

  const [view, setView] = useState<"original" | "redacted">("original");
  const [redacted, setRedacted] = useState<RedactedPreview | null>(null);
  const [redactedProblem, setRedactedProblem] = useState<string | null>(null);
  const [originalDocx, setOriginalDocx] = useState<string | null>(null);
  const isPages = fileType === "pdf" || fileType === "image";
  const shows: "pages" | "docx" | "text" | "building" =
    view === "original"
      ? isPages
        ? "pages"
        : fileType === "docx"
          ? "docx"
          : "text"
      : (redacted?.kind ?? "building");
  const warnings = useRuleStore((state) => state.warnings);

  const [page, setPageNumber] = useState(1);
  // The document-properties block is a view of its own, not a page.
  const [showProperties, setShowProperties] = useState(false);
  const setPage = useCallback((value: number | ((current: number) => number)) => {
    setShowProperties(false);
    setPageNumber(value);
  }, []);
  const [zoom, setZoom] = useState(1);
  const [query, setQuery] = useState("");
  const [activeHit, setActiveHit] = useState(0);

  const contentRef = useRef<HTMLDivElement>(null);
  const pageRef = useRef<HTMLDivElement>(null);

  const allSegments = useMemo(
    () => (view === "redacted" ? (redacted?.segments ?? []) : (preview?.segments ?? [])),
    [view, redacted, preview],
  );
  const segments = useMemo(() => pagedSegments(allSegments), [allSegments]);
  const properties = useMemo(() => propertiesSegment(allSegments), [allSegments]);
  // The page number a match location uses for the page on screen. It differs
  // from the position when a page without text is skipped, and the properties
  // block is page 0.
  const currentSegment = showProperties ? properties : segments[page - 1];
  const currentPageNumber = showProperties
    ? 0
    : currentSegment === undefined
      ? page
      : pageNumberOfSegment(currentSegment, page - 1);

  /** Matches that carry a page number, grouped by page. */
  const pageNumbers = useMemo(() => {
    const found = new Set<number>();
    for (const match of matches) {
      const number = pageOf(match);
      if (number !== null) found.add(number);
    }
    return [...found].sort((a, b) => a - b);
  }, [matches]);

  const matchesOnPage = useMemo(
    () => matches.filter((match) => (pageOf(match) ?? 1) === currentPageNumber),
    [matches, currentPageNumber],
  );

  const totalPages = Math.max(
    1,
    segments.length > 0 ? segments.length : pageNumbers.length > 0 ? Math.max(...pageNumbers) : 1,
  );

  const hits = useMemo(() => findInSegments(allSegments, query), [allSegments, query]);

  // Only the hits on the page being rendered, each keeping the index it has in
  // the whole document so the active highlight still refers to the right one.
  const hitsOnPage = useMemo(() => {
    if (currentSegment === undefined) return [];
    return hits
      .map((hit, globalIndex) => ({ ...hit, globalIndex }))
      .filter((hit) => hit.segmentId === currentSegment.segment_id);
  }, [hits, currentSegment]);

  useEffect(() => {
    setView("original");
    setViewPage(1);
    setPicture(null);
    setViewPages(1);
  }, [sourcePath]);
  // After an export the user sees what was written.
  useEffect(() => {
    if (outputPath !== null) setView("redacted");
  }, [outputPath]);

  // The redacted result, rebuilt whenever anything it depends on changes. A
  // result for settings the user has since left is dropped.
  useEffect(() => {
    if (view !== "redacted" || sourcePath === null) return;
    let wanted = true;
    setRedacted(null);
    setRedactedProblem(null);
    setPicture(null);
    const extension = outputExtension(fileType ?? "txt", sourcePath);
    // shortcut: a build already running is not cancelled, only ignored; register
    // builds as jobs if scanned PDFs make this slow.
    const timer = setTimeout(() => {
      buildRedactedPreview(buildRedactionRequest(sourcePath, `preview.${extension}`, null)).then(
        (result) => {
          if (wanted) setRedacted(result);
        },
        (thrown: unknown) => {
          if (wanted) setRedactedProblem((thrown as Error).message);
        },
      );
    }, REBUILD_DELAY_MS);
    return () => {
      wanted = false;
      clearTimeout(timer);
    };
  }, [view, sourcePath, fileType, activeRules, settings, regionsVersion]);

  // The whole original Word file, held only while Original shows it.
  useEffect(() => {
    if (shows !== "docx" || view !== "original") return;
    let wanted = true;
    readOriginalDocx().then(
      (bytes) => {
        if (wanted) setOriginalDocx(bytes);
      },
      (thrown: unknown) => {
        if (wanted) setRedactedProblem((thrown as Error).message);
      },
    );
    return () => {
      wanted = false;
      setOriginalDocx(null);
    };
  }, [shows, view, sourcePath]);

  const [viewPage, setViewPage] = useState(1);
  const [picture, setPicture] = useState<PagePreview | null>(null);
  const [pictureProblem, setPictureProblem] = useState<string | null>(null);
  // Kept while the next picture loads, so the pages can still be turned.
  const [viewPages, setViewPages] = useState(1);
  const pageView = shows === "pages";

  useEffect(() => {
    if (!pageView || sourcePath === null) return;
    let wanted = true;
    setPicture(null);
    setPictureProblem(null);
    (view === "original"
      ? renderPagePreview(sourcePath, viewPage, PAGE_VIEW_WIDTH_PX)
      : redacted === null
        ? new Promise<PagePreview>(() => {})
        : renderRedactedPage(redacted.generation, viewPage, PAGE_VIEW_WIDTH_PX)
    ).then(
      (result) => {
        if (!wanted) return;
        setPicture(result);
        setViewPages(result.page_count);
      },
      (thrown: unknown) => {
        if (wanted) setPictureProblem((thrown as Error).message);
      },
    );
    return () => {
      wanted = false;
    };
  }, [pageView, view, redacted, sourcePath, viewPage]);

  const shownPage = pageView ? viewPage : page;
  const shownTotal = pageView ? viewPages : totalPages;
  const turn = (delta: number): void => {
    const next = (value: number) => Math.min(shownTotal, Math.max(1, value + delta));
    if (pageView) setViewPage(next);
    else setPage(next);
  };

  /** Follow the active hit to the page that contains it. */
  useEffect(() => {
    const hit = hits[activeHit];
    if (hit === undefined) return;
    if (properties !== undefined && properties.segment_id === hit.segmentId) {
      setShowProperties(true);
      return;
    }
    const index = segments.findIndex((segment) => segment.segment_id === hit.segmentId);
    if (index !== -1) setPage(index + 1);
  }, [activeHit, hits, segments, properties, setPage]);

  /** A page number from the match list: 0 is the document properties. */
  const selectPageNumber = useCallback(
    (pageNumber: number) => {
      if (pageNumber === 0) {
        if (properties !== undefined) setShowProperties(true);
        return;
      }
      const index = indexOfPageNumber(segments, pageNumber);
      setPage(index === -1 ? pageNumber : index + 1);
    },
    [segments, properties, setPage],
  );

  const stepHit = useCallback(
    (delta: number) => {
      if (hits.length === 0) return;
      setActiveHit((current) => (current + delta + hits.length) % hits.length);
    },
    [hits.length],
  );

  /**
   * Scale so the widest line fits the visible width.
   *
   * The measurement is taken at the current zoom and divided back out, so one
   * pass is enough: the content does not wrap, so its scroll width is the true
   * width at the current scale.
   */
  const fitToWidth = useCallback(() => {
    // Pictures and Word pages are already sized to the width.
    if (shows !== "text") {
      setZoom(1);
      return;
    }
    const element = contentRef.current;
    if (element === null) return;
    const widthAtZoomOne = element.scrollWidth / zoom;
    if (widthAtZoomOne <= 0) return;
    setZoom(clampZoom(element.clientWidth / widthAtZoomOne));
  }, [zoom, shows]);

  const toggleFullscreen = useCallback(() => {
    const element = pageRef.current;
    if (element === null) return;
    if (document.fullscreenElement === null) {
      void element.requestFullscreen();
    } else {
      void document.exitFullscreen();
    }
  }, []);

  if (sourcePath === null) {
    return (
      <section className="panel col" aria-labelledby="preview-heading">
        <h2 className="col-title" id="preview-heading">
          <span aria-hidden="true">📄</span> Document Preview
        </h2>

        <div className="empty-drop">
          <p className="empty-drop__title">No document open</p>
          <button type="button" className="primary" onClick={() => void pick()}>
            Choose a file
          </button>
          <p className="empty-drop__formats">
            Supported formats
            <br />
            PDF • TXT • CSV • JSON • MD • DOCX • XLSX • PPTX • HTML
            <br />
            PNG • JPEG • TIFF
          </p>
          <p className="empty-drop__note">
            Your documents remain on this device. Internet access is not required.
          </p>
        </div>
      </section>
    );
  }

  const current = currentSegment;

  return (
    <section className="panel col" aria-labelledby="preview-heading">
      <h2 className="col-title" id="preview-heading">
        <span aria-hidden="true">📄</span> Document Preview
      </h2>

      <div className="preview__toolbar">
        <button
          type="button"
          onClick={() => turn(-1)}
          disabled={shows === "docx" || ((pageView || !showProperties) && shownPage <= 1)}
          aria-label="Previous page"
        >
          ‹
        </button>
        <span className="preview__page" aria-live="polite">
          {showProperties && !pageView ? PROPERTIES_LABEL : `${shownPage} / ${shownTotal}`}
        </span>
        <button
          type="button"
          onClick={() => turn(1)}
          disabled={shows === "docx" || ((pageView || !showProperties) && shownPage >= shownTotal)}
          aria-label="Next page"
        >
          ›
        </button>

        <button
          type="button"
          onClick={() => setZoom((value) => clampZoom(value - ZOOM_STEP))}
          disabled={zoom <= MIN_ZOOM}
          aria-label="Zoom out"
        >
          −
        </button>
        <span className="small muted" aria-live="polite">
          {Math.round(zoom * 100)}%
        </span>
        <button
          type="button"
          onClick={() => setZoom((value) => clampZoom(value + ZOOM_STEP))}
          disabled={zoom >= MAX_ZOOM}
          aria-label="Zoom in"
        >
          +
        </button>
        <button type="button" onClick={fitToWidth}>
          Fit to Width
        </button>
        <span role="group" aria-label="Preview source">
          <button
            type="button"
            aria-pressed={view === "original"}
            onClick={() => {
              setView("original");
              // After an export the text preview holds the output; show the source.
              if (!previewIsSource) void loadPreview(null);
            }}
          >
            Original
          </button>
          <button
            type="button"
            aria-pressed={view === "redacted"}
            onClick={() => setView("redacted")}
          >
            Redacted
          </button>
        </span>

        <div className="search-box">
          <span aria-hidden="true">🔍</span>
          <label className="visually-hidden" htmlFor="document-search">
            Search document
          </label>
          <input
            id="document-search"
            type="search"
            value={query}
            placeholder="Search document…"
            autoComplete="off"
            onChange={(event) => {
              setQuery(event.target.value);
              setActiveHit(0);
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                stepHit(event.shiftKey ? -1 : 1);
              }
            }}
          />
        </div>

        {query.trim() !== "" && (
          <span className="small muted" aria-live="polite">
            {hits.length === 0 ? "No matches" : `${activeHit + 1} / ${hits.length}`}
          </span>
        )}
        <button
          type="button"
          onClick={() => stepHit(-1)}
          disabled={hits.length === 0}
          aria-label="Previous match"
        >
          ↑
        </button>
        <button
          type="button"
          onClick={() => stepHit(1)}
          disabled={hits.length === 0}
          aria-label="Next match"
        >
          ↓
        </button>

        <button type="button" onClick={toggleFullscreen} aria-label="Fullscreen preview">
          ⛶
        </button>
      </div>

      {warnings.length > 0 && (
        <div className="notice notice--warning" role="status">
          <strong>Unsupported content</strong>
          <ul>
            {warnings.map((warning) => (
              <li key={warning}>{warning}</li>
            ))}
          </ul>
        </div>
      )}

      {outputPath !== null && (
        <div className="notice notice--success" role="status">
          Redacted output written to <code>{outputPath}</code>
        </div>
      )}

      <dl className="rules__stats preview__stats">
        <div>
          <dt>Document</dt>
          <dd>
            <strong>{fileName}</strong>
          </dd>
        </div>
        <div>
          <dt>Type</dt>
          <dd>{fileType}</dd>
        </div>
        <div>
          <dt>Size</dt>
          <dd>{formatFileSize(fileSize)}</dd>
        </div>
        <div>
          <dt>Matches</dt>
          <dd>
            <strong data-testid="match-count">{matches.length}</strong>
          </dd>
        </div>
      </dl>

      <div className="preview-body">
        <div className="page" ref={pageRef}>
          {redactedProblem !== null && <p role="alert">{redactedProblem}</p>}
          {shows === "building" ? (
            redactedProblem === null && (
              <p className="empty-state" role="status">
                Building the redacted preview…
              </p>
            )
          ) : shows === "docx" ? (
            <div className="preview__scroll">
              <p className="field__hint">
                A close likeness of the Word layout: fonts and page breaks can differ.
              </p>
              {(view === "original" ? originalDocx : redacted?.docx_base64) ? (
                <WordPage
                  base64={(view === "original" ? originalDocx : redacted?.docx_base64) ?? ""}
                  zoom={zoom}
                />
              ) : (
                <p className="empty-state">Loading the document…</p>
              )}
            </div>
          ) : pageView ? (
            <div className="preview__scroll">
              {pictureProblem !== null && <p role="alert">{pictureProblem}</p>}
              {picture !== null && (
                <img
                  alt={`Page ${picture.page} as it looks`}
                  src={`data:image/png;base64,${picture.png_base64}`}
                  style={{ width: `${zoom * 100}%` }}
                />
              )}
            </div>
          ) : current === undefined ? (
            <p className="empty-state">
              {preview === null ? "Loading the document preview…" : `No text on page ${page}.`}
            </p>
          ) : (
            <div className="preview__scroll">
              <div className="preview__content" ref={contentRef} style={{ fontSize: `${zoom}rem` }}>
                {renderContent(current.content, hitsOnPage, activeHit, tags)}
              </div>
            </div>
          )}

          {matches.length > 0 && view === "original" && shows === "text" && (
            <p className="field__hint">
              Values the active rules detected are hidden in this preview and shown as •. Text no
              rule has detected is shown as written, so it can still contain sensitive information.
              Choose Redacted to see the document as it will be exported.
            </p>
          )}
        </div>

        <details className="preview__matches">
          <summary>Matches by category ({matches.length})</summary>
          <MatchSummary
            matches={matches}
            page={currentPageNumber}
            onSelectPage={selectPageNumber}
          />
          <MatchViewer matches={matchesOnPage} page={currentPageNumber} />
        </details>
      </div>
    </section>
  );
}
