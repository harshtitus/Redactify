/**
 * AI-assisted workflow dialog (PRD FR-020 to FR-025; UI spec section 8.5).
 *
 * Two stages, in order:
 *
 * 1. Reconcile — the user names the document the external AI tool returned
 *    and the recovery container; the backend analyses the placeholders and
 *    returns a report that never contains an original value.
 * 2. Restore — the user reviews a masked preview, approves categories (and
 *    gives a separate approval for each high-risk category), resolves the rows
 *    that require a decision, and confirms. Nothing is restored without a
 *    category approval (TRD 1.4 section 46.6, DEV-2). The decisions and
 *    approvals name placeholders and categories only; the backend validates
 *    them against the authenticated mapping.
 *
 * The password lives in local state for the request and is cleared afterwards.
 * It is never written to a store, to local storage, or to a log
 * (PRD section 10.5, TRD 1.3 section 12.6).
 */

import { useEffect, useRef, useState, type FormEvent } from "react";

import {
  aiAssistedRestore,
  pickReturnedDocument,
  previewRehydration,
  reconcileDocument,
} from "../../services/aiAssistedService";
import { chooseSaveLocation } from "../../services/documentService";
import * as recoveryService from "../../services/recoveryService";
import { besideDocument, fileTypeOf, savePathProblem } from "../../services/savePath";
import { describeParts } from "../../types/recovery";
import { useModalBehaviour } from "../dialogs/useModalBehaviour";
import { DialogErrorNotice, toDialogError, type DialogError } from "../dialogs/DialogErrorNotice";
import {
  placeholderStatusLabel,
  reconciliationStatusLabel,
  restorationStatusLabel,
  type ConflictDecision,
  type PlaceholderReconciliationResult,
  type PreviewGroup,
  type ReconciliationReport,
  type RestorationApproval,
  type RestorationDecision,
  type RestorationReport,
} from "../../types/aiAssisted";

interface AiAssistDialogProps {
  onClose: () => void;
  /**
   * Paths to start from, when the dialog is opened from a failed exact
   * restore (TRD 1.4 section 44.2.1). The user still reviews and confirms
   * everything; nothing is restored until they confirm.
   */
  initialReturnedPath?: string;
  initialRecoveryPath?: string;
  /** The "Restore to" name the user already chose in the Restore window. */
  initialRestoredPath?: string;
  /**
   * The password the user already typed in the Restore window. Held only in
   * this dialog's local state, like a typed one, and cleared after restoring.
   */
  initialPassword?: string;
  /**
   * Reconcile and build the approval preview as soon as the dialog opens: the
   * user pressed "Restore Document" on an edited document. Nothing is
   * restored until the user approves categories and presses
   * "Restore approved placeholders" (TRD 1.4 section 46.6, DEV-2).
   */
  rehydrateOnOpen?: boolean;
}

/** The decisions a review row can record. */
const DECISION_CHOICES: { value: ConflictDecision; label: string }[] = [
  { value: "confirm_association", label: "Confirm association" },
  { value: "reject_association", label: "Reject association" },
  { value: "leave_unresolved", label: "Leave unresolved" },
  { value: "exclude_from_restoration", label: "Exclude from restoration" },
];

/**
 * The decisions a row offers (TRD 1.4 section 46.4, DEV-16, D-109): Confirm
 * and Reject only for an altered tag with exactly one candidate.
 */
function choicesFor(result: PlaceholderReconciliationResult): typeof DECISION_CHOICES {
  const single = result.status === "altered" && result.candidate_matches.length === 1;
  return single
    ? DECISION_CHOICES
    : DECISION_CHOICES.filter(
        (choice) => choice.value !== "confirm_association" && choice.value !== "reject_association",
      );
}

/** Rows that require an explicit decision before restoration (TRD 1.3 §46.4). */
function requiresDecision(result: PlaceholderReconciliationResult): boolean {
  return result.status === "altered" || result.status === "ambiguous";
}

export function AiAssistDialog({
  onClose,
  initialReturnedPath = "",
  initialRecoveryPath = "",
  initialRestoredPath = "",
  initialPassword = "",
  rehydrateOnOpen = false,
}: AiAssistDialogProps): JSX.Element {
  const modal = useModalBehaviour(onClose);
  // Errors are shown in this window, beneath the button that caused them,
  // not in the main window's banner behind the dialog.
  const [reconcileError, setReconcileError] = useState<DialogError | null>(null);
  const [restoreError, setRestoreError] = useState<DialogError | null>(null);

  const [returnedPath, setReturnedPath] = useState(initialReturnedPath);
  const [recoveryPath, setRecoveryPath] = useState(initialRecoveryPath);
  const [password, setPassword] = useState(initialPassword);
  // Where the restored document is written. The user names it; it used to be
  // derived silently as `<returned>.restored`.
  const [restoredPath, setRestoredPath] = useState(initialRestoredPath);
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<ReconciliationReport | null>(null);
  const [restoreReport, setRestoreReport] = useState<RestorationReport | null>(null);

  /** One decision per placeholder that requires review, keyed by identifier. */
  const [decisions, setDecisions] = useState<Record<string, RestorationDecision>>({});

  /** The masked preview, grouped by category (TRD 1.4 section 46.6 item 1). */
  const [groups, setGroups] = useState<PreviewGroup[]>([]);
  /** Category approvals; every category starts unapproved (D-85). */
  const [approved, setApproved] = useState<ReadonlySet<string>>(() => new Set());
  const [approvedHighRisk, setApprovedHighRisk] = useState<ReadonlySet<string>>(() => new Set());
  const [markedHighRisk, setMarkedHighRisk] = useState<ReadonlySet<string>>(() => new Set());
  /** Token-group approval (D-95): placeholders unticked inside an approved category. */
  const [excludedPlaceholders, setExcludedPlaceholders] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  // D-126 (DEF-13): single occurrences kept as tags, keyed `placeholder#index`.
  const [keptOccurrences, setKeptOccurrences] = useState<ReadonlySet<string>>(() => new Set());

  const canReconcile = returnedPath !== "" && recoveryPath !== "" && password !== "";

  const browseReturned = async (): Promise<void> => {
    const chosen = await pickReturnedDocument();
    if (chosen !== null) {
      setReturnedPath(chosen);
      requestCheck();
    }
  };

  // The restored document keeps the returned document's format.
  const returnedType = fileTypeOf(returnedPath);
  const restoredProblem =
    restoredPath.trim() === "" ? null : savePathProblem(restoredPath, returnedType);
  const restoredIsInput =
    restoredPath !== "" && (restoredPath === returnedPath || restoredPath === recoveryPath);
  const restoredReady =
    restoredPath.trim() !== "" && restoredProblem?.kind !== "missing-type" && !restoredIsInput;

  const browseRestored = async (): Promise<void> => {
    const fallback = returnedType === "" ? "restored" : `restored.${returnedType}`;
    const choice = await chooseSaveLocation(besideDocument(returnedPath, fallback), returnedType);
    if (choice.kind === "cancelled") return;
    // A missing type or a mismatch is shown beside the field (below).
    setRestoredPath(choice.path);
  };

  const browseRecovery = async (): Promise<void> => {
    const chosen = await recoveryService.pickRecoveryFile();
    if (chosen !== null) {
      setRecoveryPath(chosen);
      requestCheck();
    }
  };

  // There is no Reconcile button: the check runs on open (rehydrateOnOpen),
  // after a Browse choice, when a field loses focus, and on Enter, once all
  // three fields are filled. Never per keystroke, so a half-typed password
  // raises no error. A blur re-runs only when a value changed since the last
  // check; Enter always re-runs, which is how a failed check is retried.
  const lastChecked = useRef<string | null>(null);
  const [checkRequest, setCheckRequest] = useState(0);
  const requestCheck = (): void => setCheckRequest((current) => current + 1);
  const checkKey = `${returnedPath}\u0000${recoveryPath}\u0000${password}`;
  useEffect(() => {
    if (checkRequest === 0 || !canReconcile || busy) return;
    if (lastChecked.current === checkKey) return;
    void runReconcile();
  }, [checkRequest]);

  const submitReconcile = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    lastChecked.current = null;
    requestCheck();
  };

  // Once only, even under React's development double-mount.
  const rehydratedOnOpen = useRef(false);
  useEffect(() => {
    if (!rehydrateOnOpen || rehydratedOnOpen.current) return;
    rehydratedOnOpen.current = true;
    // Reconcile and preview only; restoring waits for the user's approval.
    void runReconcile();
  }, []);

  async function runReconcile(): Promise<ReconciliationReport | null> {
    if (!canReconcile) return null;
    lastChecked.current = checkKey;
    setBusy(true);
    setReport(null);
    setRestoreReport(null);
    setReconcileError(null);
    setRestoreError(null);

    setGroups([]);
    setApproved(new Set());
    setApprovedHighRisk(new Set());
    setMarkedHighRisk(new Set());
    setExcludedPlaceholders(new Set());
    setKeptOccurrences(new Set());

    try {
      const response = await reconcileDocument(returnedPath, recoveryPath, password);
      const previewed = await previewRehydration(returnedPath, recoveryPath, password);
      setReport(response.report);
      setGroups(previewed.preview.groups);
      // The password is kept for the restoration stage that follows, which
      // opens the container again and is authenticated separately; it is
      // cleared once restoration has run.
      return response.report;
    } catch (error) {
      setReconcileError(toDialogError(error));
      return null;
    } finally {
      setBusy(false);
    }
  }

  const buildDecisionList = (): RestorationDecision[] =>
    Object.values(decisions).filter((decision) => {
      const result = report?.results.find(
        (candidate) => candidate.placeholder === decision.placeholder,
      );
      if (result === undefined) return false;
      // An altered identifier is only restored with a confirmed candidate;
      // any other recorded choice means "leave it alone".
      if (result.status === "altered" && decision.decision === "confirm_association") {
        return decision.candidate !== null;
      }
      return true;
    });

  const submitRestore = async (): Promise<void> => {
    if (report === null) return;
    await runRestore(buildDecisionList());
  };

  async function runRestore(chosen: RestorationDecision[]): Promise<void> {
    if (recoveryPath === "" || password === "" || !restoredReady) {
      if (!restoredReady) {
        setRestoreError({
          code: "OUTPUT_NOT_NAMED",
          message: 'Name a new file under "Save restored document as", then restore.',
        });
      }
      return;
    }
    setBusy(true);
    setRestoreError(null);
    try {
      const response = await aiAssistedRestore({
        returned_path: returnedPath,
        recovery_path: recoveryPath,
        password,
        // The user-named destination; the backend also refuses to overwrite
        // either input.
        output_path: restoredPath,
        decisions: chosen,
        approval: buildApproval(),
      });
      setRestoreReport(response.report);
      setPassword("");
    } catch (error) {
      setRestoreError(toDialogError(error));
    } finally {
      setBusy(false);
    }
  }

  const recordDecision = (result: PlaceholderReconciliationResult, decision: ConflictDecision) => {
    const candidate: string | null =
      decision === "confirm_association" && result.candidate_matches.length === 1
        ? (result.candidate_matches[0] ?? null)
        : null;
    const next: RestorationDecision = {
      placeholder: result.placeholder,
      candidate,
      decision,
    };
    setDecisions((previous) => ({ ...previous, [result.placeholder]: next }));
  };

  const isHighRisk = (group: PreviewGroup): boolean =>
    group.high_risk || markedHighRisk.has(group.category);
  /** D-95: a credential category is never restored, so it offers no approval. */
  const isEligible = (group: PreviewGroup): boolean => group.eligible !== false;
  const eligibleGroups = groups.filter(isEligible);

  const toggle = (
    set: (update: (previous: ReadonlySet<string>) => ReadonlySet<string>) => void,
    category: string,
    on: boolean,
  ) =>
    set((previous) => {
      const next = new Set(previous);
      if (on) next.add(category);
      else next.delete(category);
      return next;
    });

  /** A category counts as approved only with its high-risk approval when it needs one. */
  const effectivelyApproved = (group: PreviewGroup): boolean =>
    isEligible(group) &&
    approved.has(group.category) &&
    (!isHighRisk(group) || approvedHighRisk.has(group.category)) &&
    group.placeholders.some((item) => !excludedPlaceholders.has(item.placeholder));

  function buildApproval(): RestorationApproval {
    const categories = eligibleGroups
      .filter((g) => approved.has(g.category))
      .map((g) => g.category);
    const approval: RestorationApproval = {
      categories,
      high_risk_categories: categories.filter(
        (category) =>
          approvedHighRisk.has(category) &&
          groups.some((g) => g.category === category && isHighRisk(g)),
      ),
      marked_high_risk: [...markedHighRisk].filter((category) =>
        groups.some((g) => g.category === category),
      ),
    };
    const excluded = eligibleGroups
      .filter((g) => approved.has(g.category))
      .flatMap((g) => g.placeholders.map((item) => item.placeholder))
      .filter((placeholder) => excludedPlaceholders.has(placeholder));
    if (excluded.length > 0) approval.excluded_placeholders = excluded;
    const kept = eligibleGroups
      .filter((g) => approved.has(g.category))
      .flatMap((g) => g.placeholders)
      .filter((item) => !excludedPlaceholders.has(item.placeholder))
      .flatMap((item) =>
        item.excerpts
          .map((_, index) => index)
          .filter((index) => keptOccurrences.has(`${item.placeholder}#${index}`))
          .map((index) => ({ placeholder: item.placeholder, index })),
      );
    if (kept.length > 0) approval.excluded_occurrences = kept;
    return approval;
  }

  const reviewRows = report?.results.filter((result) => requiresDecision(result)) ?? [];
  const anyApproved = groups.some((group) => effectivelyApproved(group));
  // D-89 toggles: each bulk button is "pressed" while every box it sets is ticked.
  const allRestored =
    eligibleGroups.length > 0 &&
    eligibleGroups.every((group) => approved.has(group.category)) &&
    excludedPlaceholders.size === 0;
  const highRiskGroups = eligibleGroups.filter((group) => isHighRisk(group));
  const allHighRiskApproved =
    highRiskGroups.length > 0 &&
    highRiskGroups.every(
      (group) => approved.has(group.category) && approvedHighRisk.has(group.category),
    );
  const normalGroups = eligibleGroups.filter((group) => !group.high_risk);
  const allMarked =
    normalGroups.length > 0 && normalGroups.every((group) => markedHighRisk.has(group.category));
  const canRestore =
    report !== null &&
    password !== "" &&
    restoredReady &&
    !busy &&
    anyApproved &&
    reviewRows.every((row) => decisions[row.placeholder] !== undefined);

  return (
    <div className="dialog-backdrop" role="presentation" onClick={onClose}>
      <div
        className="dialog dialog--wide"
        role="dialog"
        aria-modal="true"
        aria-labelledby="ai-assist-title"
        ref={modal.ref}
        tabIndex={-1}
        onKeyDown={modal.onKeyDown}
        onClick={(event) => event.stopPropagation()}
      >
        <div className="dialog__header" id="ai-assist-title">
          AI-assisted restore
        </div>

        <form className="dialog__body" onSubmit={(event) => void submitReconcile(event)}>
          <p>
            Name the document the external AI tool returned and the recovery file that was created
            with it. Redactify never sends documents anywhere: you provided the sanitised document
            to the external tool yourself, and you are responsible for that service&apos;s data
            handling terms.
          </p>

          <div className="field">
            <label htmlFor="ai-returned">Returned document</label>
            <div className="output-row">
              <input
                id="ai-returned"
                type="text"
                value={returnedPath}
                onChange={(event) => setReturnedPath(event.target.value)}
                onBlur={requestCheck}
                required
              />
              <button
                type="button"
                aria-label="Choose the returned document"
                onClick={() => void browseReturned()}
              >
                Browse
              </button>
            </div>
            <span className="field__hint">
              The modified document the external tool gave back. It is never overwritten.
            </span>
          </div>

          <div className="field">
            <label htmlFor="ai-recovery">Recovery file</label>
            <div className="output-row">
              <input
                id="ai-recovery"
                type="text"
                value={recoveryPath}
                onChange={(event) => setRecoveryPath(event.target.value)}
                onBlur={requestCheck}
                required
              />
              <button
                type="button"
                aria-label="Choose the recovery file"
                onClick={() => void browseRecovery()}
              >
                Browse
              </button>
            </div>
            <span className="field__hint">
              The .rcpt file created by the AI-assisted redaction.
            </span>
          </div>

          <div className="field">
            <label htmlFor="ai-password">Password</label>
            <input
              id="ai-password"
              type="password"
              value={password}
              autoComplete="new-password"
              onChange={(event) => setPassword(event.target.value)}
              onBlur={requestCheck}
              required
            />
            <span className="field__hint">
              The recovery password used when the document was redacted.
            </span>
          </div>

          {/* Enter in a field submits the form and re-runs the check. */}
          <button type="submit" hidden aria-hidden="true" tabIndex={-1} />
          {busy && report === null ? (
            <p className="field__hint" role="status">
              Checking the returned document…
            </p>
          ) : null}

          <DialogErrorNotice error={reconcileError} testId="reconcile-error" />

          {report === null ? (
            <div className="dialog__footer">
              <button type="button" onClick={onClose}>
                Close
              </button>
            </div>
          ) : null}
        </form>

        {report !== null && (
          <section className="dialog__body" aria-label="Reconciliation report">
            <div className="notice" role="status">
              <strong>{reconciliationStatusLabel(report.status)}</strong> — {report.exact_matches}{" "}
              exact, {report.missing_placeholders} missing, {report.unknown_placeholders} unknown,{" "}
              {report.altered_placeholders} altered, {report.duplicated_occurrences} with additional
              occurrences, {report.ambiguous_placeholders} ambiguous.
            </div>

            {report.warnings.map((warning) => (
              <div key={warning} className="notice notice--warning" role="status">
                {warning}
              </div>
            ))}

            <table className="ai-table">
              <caption className="visually-hidden">Placeholder reconciliation results</caption>
              <thead>
                <tr>
                  <th scope="col">Placeholder</th>
                  <th scope="col">Status</th>
                  <th scope="col">Occurrences</th>
                  <th scope="col">Candidates</th>
                  <th scope="col">Decision</th>
                </tr>
              </thead>
              <tbody>
                {report.results.map((result) => (
                  <tr key={result.placeholder}>
                    <td>{result.placeholder}</td>
                    <td>{placeholderStatusLabel(result.status)}</td>
                    <td>
                      {result.actual_occurrences} of {result.expected_occurrences}
                    </td>
                    <td>{result.candidate_matches.join(", ") || "—"}</td>
                    <td>
                      {requiresDecision(result) ? (
                        <select
                          aria-label={`Decision for ${result.placeholder}`}
                          value={decisions[result.placeholder]?.decision ?? ""}
                          onChange={(event) =>
                            recordDecision(result, event.target.value as ConflictDecision)
                          }
                        >
                          <option value="" disabled>
                            Choose…
                          </option>
                          {choicesFor(result).map((choice) => (
                            <option key={choice.value} value={choice.value}>
                              {choice.label}
                            </option>
                          ))}
                        </select>
                      ) : result.status === "exact_match" ||
                        result.status === "duplicate_occurrence" ? (
                        "Restored if its category is approved"
                      ) : (
                        "Left unchanged"
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>

            <fieldset className="ai-approval" aria-label="Approve categories to restore">
              <legend>Approve what may be restored</legend>
              <p className="field__hint">
                Nothing is restored until you approve its category. Values are shown masked: the
                first character and the length only. High-risk categories need a second approval.
              </p>
              <div className="ai-approval__bulk">
                <button
                  type="button"
                  disabled={eligibleGroups.length === 0}
                  aria-pressed={allRestored}
                  onClick={() => {
                    // D-89: Restore all gives the category approvals only. The
                    // high-risk second approvals are given per category or with
                    // "Approve all high-risk categories". Pressed again, it
                    // withdraws every approval.
                    if (allRestored) {
                      setApproved(new Set());
                      setApprovedHighRisk(new Set());
                      setExcludedPlaceholders(new Set());
                      setKeptOccurrences(new Set());
                      return;
                    }
                    setApproved(new Set(eligibleGroups.map((group) => group.category)));
                    setExcludedPlaceholders(new Set());
                    setKeptOccurrences(new Set());
                  }}
                >
                  Restore all
                </button>{" "}
                <button
                  type="button"
                  disabled={normalGroups.length === 0}
                  aria-pressed={allMarked}
                  onClick={() => {
                    if (allMarked) {
                      // Unmarking also drops the second approvals those marks
                      // needed, so a later re-mark asks for them again.
                      const unmarked = new Set(markedHighRisk);
                      setMarkedHighRisk(new Set());
                      setApprovedHighRisk(
                        (current) =>
                          new Set([...current].filter((category) => !unmarked.has(category))),
                      );
                      return;
                    }
                    setMarkedHighRisk(new Set(normalGroups.map((group) => group.category)));
                  }}
                >
                  Mark all as high-risk
                </button>
                {markedHighRisk.size > 1 ? (
                  <>
                    {" "}
                    <button
                      type="button"
                      aria-pressed={allHighRiskApproved}
                      onClick={() => {
                        const highRisk = highRiskGroups.map((group) => group.category);
                        if (allHighRiskApproved) {
                          setApprovedHighRisk(new Set());
                          return;
                        }
                        // The second approval needs the first, so both are given.
                        setApproved((current) => new Set([...current, ...highRisk]));
                        setApprovedHighRisk(new Set(highRisk));
                      }}
                    >
                      Approve all high-risk categories
                    </button>
                  </>
                ) : null}
                <p className="field__hint">
                  Restore all approves every category. High-risk categories still need their second
                  approval, one by one or with Approve all high-risk categories (D-89).
                </p>
              </div>
              {groups.map((group) => {
                const highRisk = isHighRisk(group);
                if (!isEligible(group)) {
                  return (
                    <div
                      key={group.category}
                      className="ai-approval__group"
                      data-testid={`group-${group.category}`}
                    >
                      <p>
                        <strong>{group.category}</strong>: not restorable. Credentials always stay
                        as tags (D-95).
                      </p>
                      <ul>
                        {group.placeholders.map((item) => (
                          <li key={item.placeholder}>
                            <code>{item.placeholder}</code> ({item.value_length} characters)
                          </li>
                        ))}
                      </ul>
                    </div>
                  );
                }
                return (
                  <div
                    key={group.category}
                    className="ai-approval__group"
                    data-testid={`group-${group.category}`}
                  >
                    <label>
                      <input
                        type="checkbox"
                        checked={approved.has(group.category)}
                        onChange={(event) =>
                          toggle(setApproved, group.category, event.target.checked)
                        }
                      />{" "}
                      Restore {group.category} ({group.placeholders.length} tag
                      {group.placeholders.length === 1 ? "" : "s"}){highRisk ? " — high-risk" : ""}
                    </label>
                    {highRisk ? (
                      <label>
                        <input
                          type="checkbox"
                          disabled={!approved.has(group.category)}
                          checked={approvedHighRisk.has(group.category)}
                          onChange={(event) =>
                            toggle(setApprovedHighRisk, group.category, event.target.checked)
                          }
                        />{" "}
                        I also approve restoring this high-risk category
                      </label>
                    ) : null}
                    {!group.high_risk ? (
                      <label>
                        <input
                          type="checkbox"
                          checked={markedHighRisk.has(group.category)}
                          onChange={(event) =>
                            toggle(setMarkedHighRisk, group.category, event.target.checked)
                          }
                        />{" "}
                        Mark as high-risk
                      </label>
                    ) : null}
                    <ul>
                      {group.placeholders.map((item) => (
                        <li key={item.placeholder}>
                          <input
                            type="checkbox"
                            aria-label={`Include ${item.placeholder}`}
                            disabled={!approved.has(group.category)}
                            checked={
                              approved.has(group.category) &&
                              !excludedPlaceholders.has(item.placeholder)
                            }
                            onChange={(event) =>
                              toggle(
                                setExcludedPlaceholders,
                                item.placeholder,
                                !event.target.checked,
                              )
                            }
                          />{" "}
                          <code>{item.placeholder}</code> →{" "}
                          <span aria-label="masked value">{item.masked_value}</span> (
                          {item.value_length} characters, {placeholderStatusLabel(item.status)})
                          {item.excerpts.map((text, index) => (
                            <div key={index} className="ai-approval__excerpt">
                              {item.excerpts.length > 1 && (
                                <>
                                  <input
                                    type="checkbox"
                                    aria-label={`Restore ${item.placeholder} here (occurrence ${index + 1})`}
                                    disabled={
                                      !approved.has(group.category) ||
                                      excludedPlaceholders.has(item.placeholder)
                                    }
                                    checked={
                                      approved.has(group.category) &&
                                      !excludedPlaceholders.has(item.placeholder) &&
                                      !keptOccurrences.has(`${item.placeholder}#${index}`)
                                    }
                                    onChange={(event) =>
                                      toggle(
                                        setKeptOccurrences,
                                        `${item.placeholder}#${index}`,
                                        !event.target.checked,
                                      )
                                    }
                                  />{" "}
                                </>
                              )}
                              … {text} …
                            </div>
                          ))}
                        </li>
                      ))}
                    </ul>
                  </div>
                );
              })}
            </fieldset>

            <div className="field">
              <label htmlFor="ai-restored">Save restored document as</label>
              <div className="output-row">
                <input
                  id="ai-restored"
                  type="text"
                  value={restoredPath}
                  onChange={(event) => setRestoredPath(event.target.value)}
                  required
                />
                <button
                  type="button"
                  aria-label="Choose where to save the restored document"
                  onClick={() => void browseRestored()}
                >
                  Browse
                </button>
              </div>
              {restoredIsInput ? (
                <span className="field__hint" role="alert">
                  Choose a new file: the returned document and the recovery file are never
                  overwritten.
                </span>
              ) : restoredProblem !== null && restoredProblem.kind !== "ok" ? (
                <span className="field__hint" role="alert">
                  {restoredProblem.message}
                </span>
              ) : (
                <span className="field__hint">
                  A new file, in the same format as the returned document.
                </span>
              )}
            </div>

            <div className="dialog__footer">
              <span className="field__hint">
                Restoration writes a separate restored document; the returned document and the
                original are left untouched.
              </span>
              <button type="button" onClick={onClose}>
                Close
              </button>
              <button
                type="button"
                className="primary"
                disabled={!canRestore}
                onClick={() => void submitRestore()}
              >
                Restore approved placeholders
              </button>
            </div>

            <DialogErrorNotice error={restoreError} testId="restore-error" />
          </section>
        )}

        {restoreReport !== null && (
          <section className="dialog__body" aria-label="Restoration report">
            <div
              className={
                restoreReport.verification_passed
                  ? "notice notice--success"
                  : "notice notice--error"
              }
              role="status"
            >
              <strong>{restorationStatusLabel(restoreReport.status)}</strong> —{" "}
              {restoreReport.restored_entities} of {restoreReport.expected_placeholders} entities
              restored ({restoreReport.restored_occurrences} occurrences),{" "}
              {restoreReport.unresolved_entities} left unresolved
              {restoreReport.unapproved_entities !== undefined &&
              restoreReport.unapproved_entities > 0
                ? ` (${restoreReport.unapproved_entities} not approved)`
                : ""}
              {restoreReport.ineligible_entities !== undefined &&
              restoreReport.ineligible_entities > 0
                ? ` (${restoreReport.ineligible_entities} not restorable)`
                : ""}
              . Verification {restoreReport.verification_passed ? "passed" : "failed"}.
              {describeParts(restoreReport.parts)}
            </div>

            {(restoreReport.extra_occurrences ?? []).length > 0 && (
              <div className="notice notice--warning" role="status" aria-label="Extra occurrences">
                Found more often than recorded:{" "}
                {(restoreReport.extra_occurrences ?? [])
                  .map(
                    (extra) =>
                      `${extra.placeholder} (${extra.actual} found, ${extra.expected} recorded)`,
                  )
                  .join("; ")}
              </div>
            )}

            {restoreReport.warnings.map((warning) => (
              <div key={warning} className="notice notice--warning" role="status">
                {warning}
              </div>
            ))}

            <ul className="ai-decisions">
              {restoreReport.decisions.map((record) => (
                <li key={record.placeholder}>
                  {record.placeholder}: {record.decision.replace(/_/g, " ")} —{" "}
                  {record.applied
                    ? `${record.restored_occurrences} occurrence(s) restored`
                    : "left unchanged"}
                </li>
              ))}
            </ul>
          </section>
        )}
      </div>
    </div>
  );
}
