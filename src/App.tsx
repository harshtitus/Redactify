/**
 * Application shell (PRD section 9.1, UI spec section 5).
 *
 * Layout: header, file toolbar, a three-panel body (redaction rules, document
 * preview, redaction and verification), the action bar and the footer.
 *
 * This component owns the orchestration: it is the only place that sequences
 * scan, redact and verify, and it is where the "Convert File" precondition is
 * enforced.
 */

import { useCallback, useEffect, useState } from "react";

import { ActionBar } from "./components/ActionBar/ActionBar";
import { AiAssistDialog } from "./components/AiAssistDialog/AiAssistDialog";
import { AppFooter } from "./components/AppFooter/AppFooter";
import { ConfirmDialog } from "./components/dialogs/ConfirmDialog";
import { AiHandoff } from "./components/AiHandoff/AiHandoff";
import { DocumentPreview } from "./components/DocumentPreview/DocumentPreview";
import { FileToolbar } from "./components/FileToolbar/FileToolbar";
import { Header } from "./components/Header/Header";
import { RecoveryDialog, type RecoveryMode } from "./components/RecoveryDialog/RecoveryDialog";
import { RedactionPanel } from "./components/RedactionPanel/RedactionPanel";
import { RegionTool } from "./components/RegionTool/RegionTool";
import { RulesPanel } from "./components/RulesPanel/RulesPanel";
import { SettingsDialog } from "./components/SettingsDialog/SettingsDialog";

import * as documentService from "./services/documentService";
import * as recoveryService from "./services/recoveryService";
import * as redactionService from "./services/redactionService";
import { outputExtension } from "./services/savePath";

import { useApplicationStore } from "./stores/applicationStore";
import { useDocumentStore } from "./stores/documentStore";
import { useRuleStore } from "./stores/ruleStore";
import { useSettingsStore } from "./stores/settingsStore";

import {
  DEFAULT_LABEL_PREFIX,
  verificationGate,
  type PlaceholderSummary,
  type RedactionRequest,
  type VerificationReport,
} from "./types/redaction";
// Placeholder config is now part of the redaction request when labelled mode is used
import { recoveryPasswordProblem } from "./types/recovery";

/**
 * Join a directory and a file name.
 *
 * The separator follows the directory's own style, so a Windows path keeps its
 * backslashes and a POSIX path keeps its slashes. The frontend never decides
 * where a file lives -- this only builds the suggestion the save dialog opens
 * with, and the backend validates the path the user confirms.
 */
function joinPath(directory: string, file: string): string {
  const separator = directory.includes("\\") ? "\\" : "/";
  return directory.endsWith(separator) ? `${directory}${file}` : `${directory}${separator}${file}`;
}

/**
 * A fresh job id.
 *
 * The frontend names the job, because it has to know the id *before* the
 * operation finishes: an id that arrives with the response names a job that has
 * already ended, so the Cancel control could never reach it.
 */
function newJobId(): string {
  const uuid = globalThis.crypto?.randomUUID;
  if (typeof uuid === "function") return uuid.call(globalThis.crypto);
  return `job-${Date.now()}-${Math.random().toString(36).slice(2)}`;
}

export function App(): JSX.Element {
  const status = useApplicationStore((state) => state.status);
  const setStatus = useApplicationStore((state) => state.setStatus);
  const setJob = useApplicationStore((state) => state.setJob);
  const jobId = useApplicationStore((state) => state.currentJobId);
  const setError = useApplicationStore((state) => state.setError);
  const error = useApplicationStore((state) => state.error);
  const clearError = useApplicationStore((state) => state.clearError);
  const initialise = useApplicationStore((state) => state.initialise);

  const sourcePath = useDocumentStore((state) => state.sourcePath);
  const fileName = useDocumentStore((state) => state.fileName);
  const fileType = useDocumentStore((state) => state.fileType);
  const outputPath = useDocumentStore((state) => state.outputPath);
  const setOutputPath = useDocumentStore((state) => state.setOutputPath);
  const loadPreview = useDocumentStore((state) => state.loadPreview);

  const activeRules = useRuleStore((state) => state.activeRules);
  const setMatches = useRuleStore((state) => state.setMatches);
  const loadPresets = useRuleStore((state) => state.loadPresets);

  const replacementTag = useSettingsStore((state) => state.replacementTag);
  const mode = useSettingsStore((state) => state.mode);
  const replacementMode = useSettingsStore((state) => state.replacementMode);
  const replacementModeExplicit = useSettingsStore((state) => state.replacementModeExplicit);
  const formatOptions = useSettingsStore((state) => state.formatOptions);
  const outputDirectory = useSettingsStore((state) => state.outputDirectory);
  const loadSettings = useSettingsStore((state) => state.load);

  const [busy, setBusy] = useState(false);
  const [dialog, setDialog] = useState<RecoveryMode | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [aiDialogOpen, setAiDialogOpen] = useState(false);
  // Boxes drawn on the open PDF or image (D-143). The backend holds them; this
  // is only the count, so the button can say so and Convert can be gated.
  const [drawing, setDrawing] = useState(false);
  const [regionCount, setRegionCount] = useState(0);
  // Whether this build writes recovery format 4 (RFV-07); asked once. A
  // backend that cannot answer is treated as "no", so the upgrade stays off.
  const [canUpgradeRecovery, setCanUpgradeRecovery] = useState(false);
  useEffect(() => {
    let live = true;
    recoveryService
      .isRecoveryV4WriterEnabled()
      .then((enabled) => {
        if (live) setCanUpgradeRecovery(enabled === true);
      })
      .catch(() => {
        if (live) setCanUpgradeRecovery(false);
      });
    return () => {
      live = false;
    };
  }, []);
  // Paths handed over when the user chooses to rehydrate after an exact
  // restore failed (TRD 1.4 section 44.2.1). The password rides along only
  // until the AI-assisted dialog has taken it into its own local state; it is
  // dropped as soon as that dialog mounts (see the effect below).
  const [aiInitialPaths, setAiInitialPaths] = useState<{
    returned: string;
    recovery: string;
    restored: string;
    password: string;
  } | null>(
    null,
  );
  useEffect(() => {
    // The dialog read its initial values when it mounted (child effects run
    // first), so the copy held here is no longer needed.
    if (aiDialogOpen && aiInitialPaths !== null && aiInitialPaths.password !== "") {
      setAiInitialPaths({ ...aiInitialPaths, password: "" });
    }
  }, [aiDialogOpen, aiInitialPaths]);
  /** Placeholders the last AI-assisted job generated (TRD 1.3 section 41.4). */
  const [placeholders, setPlaceholders] = useState<PlaceholderSummary[]>([]);
  /**
   * What the last finished job needs from the hand-off panel (TRD 1.4 section
   * 6.4, DEV-21): whether it wrote a recovery file, and the tag prefix of a
   * labelled job. `null` until a job finishes.
   */
  const [handoff, setHandoff] = useState<{ reversible: boolean; prefix: string | null } | null>(null);
  const [verification, setVerification] = useState<VerificationReport | null>(null);
  const [elapsed, setElapsed] = useState(0);

  /**
   * Whether the irreversible-conversion consent dialog is open (UI spec
   * sections 27 and 36.1).
   *
   * The warning in the action bar is standing notice that the mode destroys
   * values; this dialog is the consent itself, so it opens only for the mode
   * that needs it.
   */
  const [confirmingConvert, setConfirmingConvert] = useState(false);

  /**
   * A save destination the user typed whose file type does not match the
   * document, held until they confirm it (see `services/savePath.ts`).
   *
   * The job is paused rather than run: the saved bytes keep the document's real
   * format whatever the name says, so the mismatch is a decision for the user
   * rather than an error.
   */
  const [pendingSave, setPendingSave] = useState<{
    kind: "convert" | "export";
    path: string;
    message: string;
  } | null>(null);

  /**
   * The recovery password, held in memory only.
   *
   * Deliberately React state rather than a store: PRD section 13.3 forbids
   * storing a password in *persistent* frontend state, and nothing here is
   * persisted, logged or written to storage. It is cleared as soon as a job
   * finishes, so it lives no longer than the request that needed it.
   */
  const [password, setPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  // True from the moment a job has used and cleared the password until the user
  // types a new one or opens another document. A cleared field is then not a
  // mistake to correct, so it is not reported as one.
  const [passwordSpent, setPasswordSpent] = useState(false);
  const editPassword = useCallback((value: string) => {
    setPasswordSpent(false);
    setPassword(value);
  }, []);
  const editConfirmPassword = useCallback((value: string) => {
    setPasswordSpent(false);
    setConfirmPassword(value);
  }, []);

  useEffect(() => {
    initialise();
    void loadSettings();
    void loadPresets();
  }, [initialise, loadSettings, loadPresets]);

  // Load the preview whenever the open document changes. It starts as the
  // source, so the user can review what would be removed.
  useEffect(() => {
    void loadPreview(null);
  }, [sourcePath, loadPreview]);

  // The backend masks every value the active rules match in the source preview
  // (DEV-28, D-87), so a rule change re-fetches it. A redacted output's
  // preview is left alone: it is shown as written.
  useEffect(() => {
    if (useDocumentStore.getState().previewIsSource) void loadPreview(null);
  }, [activeRules, loadPreview]);

  /**
   * Measure how long a job has been running.
   *
   * The bar itself is indeterminate because the backend reports no percentage,
   * but elapsed time is known rather than guessed, so it is shown.
   */
  useEffect(() => {
    if (!busy) {
      setElapsed(0);
      return;
    }

    const startedAt = Date.now();
    const timer = window.setInterval(() => {
      setElapsed(Math.floor((Date.now() - startedAt) / 1000));
    }, 1000);

    return () => window.clearInterval(timer);
  }, [busy]);

  /**
   * At least one rule must be enabled before a conversion can run (PRD 9.7).
   *
   * This counts enabled *rules*, not enabled presets. Enabling a preset
   * materialises its rules into `activeRules`, so the two are equivalent — and
   * counting presets separately would let the button enable while the engine
   * held no rules at all.
   */
  const hasUsableRule = activeRules.some((rule) => rule.enabled);

  /**
   * Whether the job can run.
   *
   * A reversible job additionally needs a usable recovery password. Without
   * this gate the request went out with `password: null`, the backend refused
   * it, and the user saw "Encryption failed." with no field to fix.
   */
  // A reversible job writes an encrypted recovery container.
  // When the replacement mode is `labelled`, the container supports rehydration
  // (restoring approved values into an AI-modified document). Fixed and blank
  // reversible jobs restore strictly only (exact hash match required).
  const reversible = mode !== "irreversible";
  const rehydrationCapable = reversible && replacementMode.kind === "labelled";
  const passwordProblem = reversible ? recoveryPasswordProblem(password, confirmPassword) : null;
  // D-141: a standalone image cannot be restored, so it takes no reversible job.
  const imageNotReversible = reversible && fileType === "image";
  // D-143: drawn boxes are irreversible-only, and are something to do on their
  // own, so a job with boxes and no rules can run.
  const boxesNeedIrreversible = reversible && regionCount > 0;
  const canAnalyse = sourcePath !== null && hasUsableRule && !busy;
  const canConvert =
    sourcePath !== null &&
    (hasUsableRule || regionCount > 0) &&
    !busy &&
    passwordProblem === null &&
    !imageNotReversible &&
    !boxesNeedIrreversible;

  /**
   * The aggregate verdict of the verification report (UI spec section 14).
   *
   * Export is gated on this: a FAILED verdict, or no report at all, must leave
   * Export disabled (PRD section 14, UI spec section 15). The report's own
   * `passed` field cannot carry "verified, with warnings the user should read
   * first", so the collapse happens here rather than at the button.
   */
  const verificationVerdict = verificationGate(verification);

  // Drop the password when it stops being needed, so it does not sit in memory
  // for the rest of the session. Switching to irreversible mode removes the
  // only reason to hold it.
  useEffect(() => {
    if (!reversible) {
      setPassword("");
      setConfirmPassword("");
    }
  }, [reversible]);

  // Closing a document clears everything derived from it, including the
  // password entered for it and any consent dialog that belonged to it.
  useEffect(() => {
    setPasswordSpent(false);
    // The backend drops boxes when a document opens or closes.
    setRegionCount(0);
    setDrawing(false);
  }, [sourcePath]);

  useEffect(() => {
    if (sourcePath === null) {
      setPassword("");
      setConfirmPassword("");
      setConfirmingConvert(false);
    }
  }, [sourcePath]);

  /**
   * Run `operation` under a job id the Cancel control can reach.
   *
   * The id is in the store before the first await and gone once the operation
   * settles, so Cancel is live while the work runs and never points at a job
   * that has already finished.
   */
  const asJob = useCallback(
    async <T,>(operation: (jobId: string) => Promise<T>): Promise<T> => {
      const jobId = newJobId();
      setJob(jobId);
      try {
        return await operation(jobId);
      } finally {
        setJob(null);
      }
    },
    [setJob],
  );

  /**
   * Scan: report what would be redacted, without writing anything.
   */
  const handleAnalyse = useCallback(async () => {
    if (sourcePath === null) return;
    setBusy(true);
    setStatus("processing");
    clearError();

    try {
      const scan = await asJob((jobId) => redactionService.scanDocument(sourcePath, jobId));
      setMatches(scan.matches, scan.warnings);
      setStatus("completed");
    } catch (thrown) {
      setError(thrown as Error);
    } finally {
      setBusy(false);
    }
  }, [sourcePath, asJob, setBusy, setStatus, clearError, setMatches]);

  /**
   * Run the redaction into a destination the user has confirmed.
   *
   * Split out from `handleConvert` because a save destination can need the
   * user's decision first — a file type that does not match the document — and
   * the job then runs from that confirmation rather than from the click.
   */
  const runConversion = useCallback(
    async (destination: string) => {
      if (sourcePath === null) return;

      const request: RedactionRequest = {
        document_id: sourcePath,
        mode,
        replacement_tag: replacementTag,
        output_path: destination,
        // Sent only for a reversible job. An irreversible run writes no
        // container, so it has no use for the value and must not receive one.
        password: reversible ? password : null,
        format_options: formatOptions,
        ocr_enabled: useSettingsStore.getState().ocrEnabled,
        // Residual-risk warnings travel with the job (TRD 1.4 section 59.7);
        // the settings decide whether they run and how sensitive W1 is.
        residual_warnings_enabled:
          useSettingsStore.getState().settings.residual_warnings_enabled ?? true,
        residual_name_threshold:
          useSettingsStore.getState().settings.residual_name_threshold ?? 2,
      };
      // Sent only when the user chose a mode. With no mode the backend applies
      // the format-aware default, so a PDF keeps its layout-preserving blank
      // (TRD section 51c).
      if (replacementModeExplicit) {
        request.replacement_mode = replacementMode;
      }
      // The placeholder format travels with the job; the backend validates it
      // and never trusts the interface to decide what a valid identifier is.
      // The prefix is the one the labelled mode carries -- the user's
      // `default_label_prefix` (TRD 1.4 sections 40.2 and 56) -- so the tag
      // the panel shows and the tag the document gets cannot disagree.
      if (rehydrationCapable && replacementMode.kind === "labelled") {
        request.placeholder_config = {
          prefix: replacementMode.prefix ?? DEFAULT_LABEL_PREFIX,
          separator: "-",
          sequence_width: 4,
          categories: {},
        };
      }

      const response = await asJob((jobId) => redactionService.applyRedactions(request, jobId));

      // Frontend-safe summaries only: identifiers and counts, never a value
      // (TRD 1.3 section 41.4). Cleared for every other mode so a previous
      // job's placeholders cannot be mistaken for this one's.
      setPlaceholders(rehydrationCapable ? (response.placeholders ?? []) : []);
      setHandoff({
        reversible,
        prefix:
          rehydrationCapable && replacementMode.kind === "labelled"
            ? (replacementMode.prefix ?? DEFAULT_LABEL_PREFIX)
            : null,
      });

      setOutputPath(destination);
      // Always assign, even when the backend sends no report: a new output
      // must not inherit the previous output's verdict, or Export would be
      // unlocked by a report for a file that no longer exists.
      setVerification(response.verification);
      setStatus("completed");

      // Show the output, not the source. Once the values have been redacted
      // away they must stop being displayed, which is the point at which they
      // are no longer recoverable.
      void loadPreview(destination);
    },
    [
      sourcePath,
      mode,
      reversible,
      rehydrationCapable,
      password,
      replacementTag,
      replacementMode,
      replacementModeExplicit,
      formatOptions,
      setOutputPath,
      asJob,
      setVerification,
      setStatus,
      loadPreview,
    ],
  );

  /**
   * Convert: scan, then apply.
   *
   * The scan runs first so the preview can show what will be redacted, and so a
   * conversion that would match nothing is visible before anything is written.
   */
  const handleConvert = useCallback(async () => {
    if (sourcePath === null) return;
    setBusy(true);
    setStatus("processing");
    clearError();

    // Set when the destination needs the user's decision before the job can
    // run. The password is deliberately kept on that path: it has not been used
    // yet, and the save the user then confirms still needs it.
    let awaitingConfirmation = false;

    try {
      const scan = await asJob((jobId) => redactionService.scanDocument(sourcePath, jobId));
      setMatches(scan.matches, scan.warnings);

      const extension = outputExtension(fileType ?? "txt", sourcePath);
      const base = `${sourcePath}.redacted.${extension}`;
      // A configured folder is a suggestion for the save dialog, not a silent
      // destination: the user still confirms where the file is written.
      const defaultOutput =
        outputDirectory === null
          ? base
          : joinPath(outputDirectory, `${fileName ?? "output"}.redacted.${extension}`);
      const choice = await documentService.chooseSaveLocation(defaultOutput, extension);

      if (choice.kind === "cancelled") {
        // Cancelling the save dialog cancels the job. The previous behaviour
        // fell back to `<source>.redacted.<ext>`, so a user who changed their
        // mind at the destination prompt still had a file written — possibly
        // overwriting one they never named (UI spec section 36.3).
        setStatus("ready");
        return;
      }

      if (choice.kind === "missing-type") {
        // The save dialog does not append a type and always offers "All files",
        // so this is a real outcome rather than a hypothetical one. Nothing is
        // written: a file with no type cannot be opened by this application or
        // by any other.
        setError({ code: "MISSING_FILE_TYPE", message: choice.message });
        setStatus("ready");
        return;
      }

      if (choice.kind === "type-mismatch") {
        // The saved bytes keep the document's real format whatever the name
        // says, so this is the user's decision rather than an error.
        setPendingSave({ kind: "convert", path: choice.path, message: choice.message });
        setStatus("ready");
        setBusy(false);
        awaitingConfirmation = true;
        return;
      }

      await runConversion(choice.path);
    } catch (thrown) {
      setError(thrown as Error);
    } finally {
      if (!awaitingConfirmation) {
        // The password has been used; drop it rather than leave it in memory
        // for the rest of the session.
        setPassword("");
        setConfirmPassword("");
        setPasswordSpent(true);
        setBusy(false);
      }
    }
  }, [
    sourcePath,
    fileName,
    fileType,
    outputDirectory,
    clearError,
    setBusy,
    setStatus,
    setError,
    setMatches,
    asJob,
    setPassword,
    setConfirmPassword,
    runConversion,
  ]);

  /**
   * The Convert File click, gated on explicit consent (UI spec sections 27,
   * 36.1).
   *
   * An irreversible job retains no recovery copy, so the requirements demand
   * the user confirm that specific consequence rather than act on a standing
   * warning alone. A reversible job keeps a recovery file, so it needs no
   * extra step: there is nothing destructive to consent to.
   */
  const handleConvertClick = useCallback(() => {
    if (!reversible) {
      setConfirmingConvert(true);
      return;
    }
    void handleConvert();
  }, [reversible, handleConvert]);

  /**
   * The irreversible Continue action: consent was given, so the job runs.
   *
   * The dialog is closed *before* the job starts. Closing it in a `finally`
   * would leave it up during the run, and every click on its buttons would
   * read as a second decision about a job already in flight.
   */
  const handleConvertConfirmed = useCallback(() => {
    setConfirmingConvert(false);
    void handleConvert();
  }, [handleConvert]);

  /**
   * Run a conversion whose save destination the user has confirmed.
   *
   * The password is still in state — the mismatch path deliberately keeps it —
   * and is dropped here, once the job has run.
   */
  const convertConfirmed = useCallback(
    async (destination: string) => {
      setBusy(true);
      clearError();
      try {
        await runConversion(destination);
      } catch (thrown) {
        setError(thrown as Error);
      } finally {
        setPassword("");
        setConfirmPassword("");
        setPasswordSpent(true);
        setBusy(false);
      }
    },
    [runConversion, clearError, setError, setPassword, setConfirmPassword, setBusy],
  );

  /** Copy the redacted output to a destination the user has confirmed. */
  const exportTo = useCallback(
    async (destination: string) => {
      if (outputPath === null) return;

      setBusy(true);
      clearError();

      try {
        await redactionService.saveRedactedDocument(outputPath, destination);
        setStatus("completed");
      } catch (thrown) {
        setError(thrown as Error);
      } finally {
        setBusy(false);
      }
    },
    [outputPath, setBusy, clearError, setError, setStatus],
  );

  /**
   * Export a copy of the redacted output to a location the user names.
   */
  const handleExport = useCallback(async () => {
    if (outputPath === null) return;

    const extension = outputExtension(fileType ?? "txt", outputPath);
    const choice = await documentService.chooseSaveLocation(outputPath, extension);

    if (choice.kind === "cancelled") return;

    if (choice.kind === "missing-type") {
      setError({ code: "MISSING_FILE_TYPE", message: choice.message });
      return;
    }

    if (choice.kind === "type-mismatch") {
      setPendingSave({ kind: "export", path: choice.path, message: choice.message });
      return;
    }

    await exportTo(choice.path);
  }, [outputPath, fileType, setError, exportTo]);

  /**
   * The "Save anyway" action on a file-type mismatch.
   *
   * The user has been told that the name does not describe the document's real
   * format and has chosen to keep it, so the job runs into the destination they
   * typed.
   */
  const handleSaveAnyway = useCallback(() => {
    const pending = pendingSave;
    setPendingSave(null);
    if (pending === null) return;

    if (pending.kind === "convert") {
      void convertConfirmed(pending.path);
      return;
    }
    void exportTo(pending.path);
  }, [pendingSave, convertConfirmed, exportTo]);

  const handleVerify = useCallback(async () => {
    if (outputPath === null) return;
    setBusy(true);
    try {
      setVerification(await asJob((jobId) => redactionService.verifyRedaction(outputPath, jobId)));
    } catch (thrown) {
      setError(thrown as Error);
    } finally {
      setBusy(false);
    }
  }, [outputPath, asJob, setError]);

  /**
   * Request cancellation of the job currently running.
   *
   * The id comes from the store rather than from a prop so the handler is
   * stable and never closes over a stale value.
   */
  const handleCancel = useCallback(() => {
    const current = useApplicationStore.getState().currentJobId;
    if (current === null) return;
    void redactionService.cancelJob(current);
  }, []);

  const handleSaveRecovery = useCallback(() => setDialog("create"), []);

  return (
    <div className="app">
      <Header />
      <FileToolbar
        onOpenSettings={() => setSettingsOpen(true)}
        onDrawBoxes={() => setDrawing(true)}
        regionCount={regionCount}
      />

      {error !== null && (
        <div className="notice notice--error" role="alert">
          <strong>{error.code}</strong>
          {error.diagnostic !== undefined && <> ({error.diagnostic})</>} — {error.message}
          <button type="button" className="ghost" onClick={clearError}>
            Dismiss
          </button>
        </div>
      )}

      <main className="app__body">
        <section className="panel col" aria-labelledby="rules-heading">
          <RulesPanel />
        </section>

        <DocumentPreview />

        <section className="panel col" aria-labelledby="redaction-heading">
          <RedactionPanel
            report={verification}
            onRunVerification={() => void handleVerify()}
            busy={busy}
            placeholders={placeholders}
            hasOutput={outputPath !== null}
            password={password}
            confirmPassword={confirmPassword}
            passwordProblem={passwordProblem}
            passwordSpent={passwordSpent}
            onPasswordChange={editPassword}
            onConfirmPasswordChange={editConfirmPassword}
          />
          {outputPath !== null && handoff !== null && (
            <AiHandoff reversible={handoff.reversible} prefix={handoff.prefix} />
          )}
        </section>
      </main>

      <ActionBar
        onAnalyse={() => void handleAnalyse()}
        onConvert={handleConvertClick}
        onExport={() => void handleExport()}
        onSaveRecovery={handleSaveRecovery}
              setDialog={setDialog}
        canUpgradeRecovery={canUpgradeRecovery}
        onVerify={() => void handleVerify()}
        onCancel={handleCancel}
        canAnalyse={canAnalyse}
        canConvert={canConvert}
        convertBlockedReason={
          boxesNeedIrreversible
            ? "Boxes can only be used with Irreversible Sanitisation."
            : passwordSpent
              ? null
              : passwordProblem
        }
        hasOutput={outputPath !== null}
        verificationGate={verificationVerdict}
        busy={busy}
        jobId={jobId}
        elapsedSeconds={elapsed}
      />

      <AppFooter />

      {drawing && sourcePath !== null && (
        <RegionTool
          documentId={sourcePath}
          onClose={(count) => {
            setDrawing(false);
            if (count !== null) setRegionCount(count);
          }}
        />
      )}

      {dialog !== null && (
        <RecoveryDialog
          mode={dialog}
          onClose={() => setDialog(null)}
          onRehydrate={(returned, recovery, restored, password) => {
            setDialog(null);
            setAiInitialPaths({ returned, recovery, restored, password });
            setAiDialogOpen(true);
          }}
        />
      )}

      {aiDialogOpen && (
        <AiAssistDialog
          initialReturnedPath={aiInitialPaths?.returned ?? ""}
          initialRecoveryPath={aiInitialPaths?.recovery ?? ""}
          initialRestoredPath={aiInitialPaths?.restored ?? ""}
          initialPassword={aiInitialPaths?.password ?? ""}
          rehydrateOnOpen={aiInitialPaths !== null && aiInitialPaths.password !== ""}
          onClose={() => {
            setAiDialogOpen(false);
            setAiInitialPaths(null);
          }}
        />
      )}

      {confirmingConvert && (
        <ConfirmDialog
          title="Permanently remove sensitive information?"
          body="This operation cannot be reversed because no recovery copy of the original sensitive content will be retained."
          confirmLabel="Continue"
          tone="danger"
          data-testid="confirm-irreversible"
          onConfirm={handleConvertConfirmed}
          onCancel={() => setConfirmingConvert(false)}
        />
      )}

      {pendingSave !== null && (
        <ConfirmDialog
          title="Save with a different file type?"
          body={pendingSave.message}
          confirmLabel="Save anyway"
          data-testid="confirm-file-type"
          onConfirm={handleSaveAnyway}
          onCancel={() => setPendingSave(null)}
        />
      )}

      {settingsOpen && <SettingsDialog onClose={() => setSettingsOpen(false)} />}

      {/* Screen-reader announcement of the current filename, so a keyboard user
          knows the document changed without the toolbar being read aloud. */}
      <span className="visually-hidden" aria-live="polite">
        {fileName === null ? "No document open" : `Open document: ${fileName}`}
      </span>

      <span className="visually-hidden" aria-live="polite">
        {status === "processing" ? "Processing" : ""}
      </span>
    </div>
  );
}
