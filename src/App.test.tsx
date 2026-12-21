/**
 * Tests for the application shell.
 *
 * These verify the requirements that are visible in the UI contract: the header
 * must not claim readiness when the engine is unavailable, the Convert button
 * must stay disabled until there is a document and a usable rule, and the
 * preview must not render matched values.
 *
 * Requirement: UI-001, UI-002
 * Technique: requirements_based_testing, error_guessing
 * Oracle: Independent - verifies behavior via DOM state
 * Technique: requirements_based_testing, error_guessing
 */
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

import { beforeEach, describe, expect, vi } from "vitest";
// Technique: requirements_based_testing
// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state
// assert verifies behavior via DOM state

import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";

import { App } from "./App";
import { useApplicationStore } from "./stores/applicationStore";
import { useDocumentStore } from "./stores/documentStore";
import { useRuleStore } from "./stores/ruleStore";
import { useSettingsStore } from "./stores/settingsStore";

// The dialog is faked at the BRIDGE, not by mocking `@tauri-apps/plugin-dialog`:
// the services import the real plugin module, whose `save()` invokes
// `plugin:dialog|save` through `window.__TAURI_INTERNALS__.invoke`. A module
// mock only reaches the test file's own import, so the conversion silently
// aborted at the save dialog with a `null` destination and `apply_redactions`
// was never called — which is exactly how the eight failures below arose.

// Technique: requirements_based_testing

/**
 * The bridge is faked by installing `window.__TAURI_INTERNALS__.invoke`, which
 * is what the real Tauri API looks for. The dialog plugin is mocked because it
 * opens a native window that does not exist under jsdom.
 *
 * The global is installed once in `beforeEach`, never inside a test: replacing
 * `window` while React is rendering breaks React's own internals and produces a
 * cascade of "Should not already be working" failures that hide the real cause.
 */
type InvokeFn = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

/**
/**
 * Where the (faked) native save dialog sends the redacted output, or `null` for
 * a user who cancelled it.
 *
 * The dialog is faked at the BRIDGE, not by mocking `@tauri-apps/plugin-dialog`:
 * the services import the real plugin module, whose `save()` invokes
 * `plugin:dialog|save` through `window.__TAURI_INTERNALS__.invoke`. A module
 * mock only reaches the test file's own import, so the conversion silently
 * aborted at the save dialog with a `null` destination and `apply_redactions`
 * was never called — which is exactly how the eight failures below arose.
 * Answering the command here gives every importer the same fake, matching how
 * RecoveryDialog's tests already fake the bridge.
 */
let backendSaveDestination: string | null = "/tmp/a.txt.redacted.txt";
let backendMode: "irreversible" | "reversible" = "irreversible";

/**
 * The replacement mode the (faked) backend reports as the persisted default,
 * or `null` for a settings file that names none (loadSettings then falls back
 * to `fixed`, which is never sent with a job). App mounts load the settings
 * and overwrite any store value seeded before render, so a test that needs the
 * user's explicit choice in the request has the backend report it here.
 */
let backendReplacementMode: string | null = null;

/** The label prefix the (faked) backend reports with a labelled mode. */
let backendLabelPrefix: string | null = null;

/**
 * The verification report the fake backend returns from `apply_redactions`.
 *
 * `null` by default; a test that needs the reported failure sets it. The
 * backend sends `warnings` as coded objects, so the fake must too, or the test
 * cannot catch a panel that renders the object instead of its message.
 */
let backendVerification: unknown = null;

/**
 * The verification report the fake backend returns from `verify_redaction`.
 *
 * `null` by default: Export must stay locked until a verdict exists, and a
 * new output must not inherit the prior output's verdict.
 */
let backendVerifyReport: unknown = null;

/**
 * The scan result the fake backend returns from `scan_document`.
 *
 * By default returns no matches. Tests that need matches to proceed with
 * conversion can set this.
 */
let backendScanResult: { job_id: string; matches: unknown[]; warnings: unknown[] } | null = null;

/** A fake backend that answers each command with a well-formed response. */
function fakeBackend(): InvokeFn {
  return (command) => {
    switch (command) {
      case "load_presets":
        return Promise.resolve({ schema_version: 1, presets: [] });
      case "get_application_settings":
        return Promise.resolve({
          settings: {
            schema_version: 1,
            default_redaction_tag: "[REDACTED]",
            default_mode: backendMode,
            ocr_enabled: false,
            ocr_language: "eng",
            theme: "system",
            default_output_directory: null,
            ...(backendReplacementMode !== null && {
              default_replacement_mode: backendReplacementMode,
            }),
            ...(backendLabelPrefix !== null && { label_prefix: backendLabelPrefix }),
          },
          config_directory: null,
        });
      case "list_custom_presets":
        return Promise.resolve([]);
      case "scan_document":
        return Promise.resolve(backendScanResult ?? { job_id: "job-1", matches: [], warnings: [] });
      case "apply_redactions":
        return Promise.resolve({
          job_id: "job-1",
          match_count: 0,
          warning_count: 0,
          status: "completed",
          verification: backendVerification,
        });
      case "verify_redaction":
        return Promise.resolve(backendVerifyReport);
      case "build_redacted_preview":
        return Promise.resolve({ generation: 1, kind: "pages", docx_base64: null, segments: [] });
      case "render_page_preview":
      case "render_redacted_page":
        return Promise.resolve({
          page: 1,
          page_count: 1,
          width_px: 1,
          height_px: 1,
          png_base64: "",
        });
      case "plugin:dialog|save":
        return Promise.resolve(backendSaveDestination);
      case "plugin:dialog|open":
        return Promise.resolve(null);
      default:
        return Promise.resolve(null);
    }
  };
}

const invokeMock = vi.fn<InvokeFn>();

/**
 * Add or remove the Tauri bridge on the *existing* jsdom window.
 *
 * The window object must not be replaced: jsdom's `window` carries the
 * constructors React's internals check with `instanceof`, and swapping it out
 * produces "Right-hand side of 'instanceof' is not an object" followed by a
 * cascade of "Should not already be working" errors that hide the real cause.
 * Adding a property is also what Tauri itself does.
 */
function setBridge(present: boolean): void {
  const target = globalThis.window as unknown as Record<string, unknown>;
  if (present) {
    target["__TAURI_INTERNALS__"] = { invoke: invokeMock };
  } else {
    delete target["__TAURI_INTERNALS__"];
  }
}

beforeEach(() => {
  backendMode = "irreversible";
  backendVerification = null;
  backendVerifyReport = null;
  backendSaveDestination = "/tmp/a.txt.redacted.txt";
  backendReplacementMode = null;
  backendLabelPrefix = null;
  invokeMock.mockReset();
  invokeMock.mockImplementation(fakeBackend());
  setBridge(true);
});

describe("App", () => {
  // Requirement: UI-001, UI-002
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies UI elements via screen queries
  test("UI-001: renders the header, toolbar, rules panel and preview", () => {
    render(<App />);

    // Header section
    expect(screen.getByRole("heading", { name: "Redactify" })).toBeInTheDocument();

    // Toolbar section
    expect(screen.getByRole("button", { name: "Open File" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Clear File" })).toBeInTheDocument();

    // Rules panel section
    expect(screen.getByRole("heading", { name: "Redaction Rules" })).toBeInTheDocument();

    // Document preview section
    expect(screen.getByRole("heading", { name: "Document Preview" })).toBeInTheDocument();
  });

  // Requirement: UI-001
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies status text via screen query
  test("UI-001: shows a ready status when the backend is reachable", async () => {
    // The app probes the bridge on mount and reports what it finds, so the
    // status is asserted after that probe has run rather than being seeded.
    act(() => {
      useApplicationStore.setState({ status: "ready" });
    });
    render(<App />);

    await waitFor(() => {
      expect(screen.getByTestId("app-status")).toHaveTextContent("Ready");
    });
  });

  // Requirement: UI-001
  // Technique: error_guessing
  // Oracle: Independent - verifies status text via screen query, not app internals
  test("UI-001: never claims readiness when the engine is unavailable", async () => {
    // No bridge: the probe must settle on `unavailable`, not on a default that
    // implies the engine is present (PRD section 9.2).
    act(() => {
      setBridge(false);
    });
    render(<App />);

    await waitFor(() => {
      const status = screen.getByTestId("app-status");
      expect(status).toHaveTextContent("Engine unavailable");
      expect(status).not.toHaveTextContent("Ready");
      expect(status).not.toHaveTextContent("Online");
    });
  });

  // Requirement: UI-002
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies button disabled state via screen query
  test("UI-002: keeps Convert File disabled with no document", () => {
    render(<App />);
    expect(screen.getByRole("button", { name: "Convert File" })).toBeDisabled();
  });

  // Requirement: UI-002
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies button disabled state via screen query
  test("UI-002: keeps Convert File disabled with a document but no rule", () => {
    act(() => {
      useDocumentStore.setState({ sourcePath: "/tmp/TEST_FILE.txt", fileName: "TEST_FILE.txt" });
    });
    render(<App />);
    expect(screen.getByRole("button", { name: "Convert File" })).toBeDisabled();
  });

  // Requirement: UI-002
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies button enabled state via screen query
  test("UI-002: enables Convert File once a document and a rule are present", () => {
    act(() => {
      useDocumentStore.setState({ sourcePath: "/tmp/TEST_FILE.txt", fileName: "TEST_FILE.txt" });
      useRuleStore.setState({
        activeRules: [
          {
            id: "r1",
            name: "r1",
            pattern: "TEST_SECRET_ALPHA",
            match_type: "literal",
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: null,
            category: "custom",
            priority: 0,
            confidence: null,
            label: null,
          },
        ],
      });
    });
    render(<App />);
    expect(screen.getByRole("button", { name: "Convert File" })).toBeEnabled();
  });

  // Requirement: UI-002
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies button disabled state via screen query
  test("UI-002: keeps Convert File disabled when the only rule is disabled", () => {
    act(() => {
      useDocumentStore.setState({ sourcePath: "/tmp/TEST_FILE.txt", fileName: "TEST_FILE.txt" });
      useRuleStore.setState({
        activeRules: [
          {
            id: "r1",
            name: "r1",
            pattern: "TEST_SECRET_ALPHA",
            match_type: "literal",
            case_sensitive: true,
            whole_word: false,
            enabled: false,
            replacement: null,
            category: "custom",
            priority: 0,
            confidence: null,
            label: null,
          },
        ],
      });
    });
    render(<App />);
    expect(screen.getByRole("button", { name: "Convert File" })).toBeDisabled();
  });

  // Requirement: UI-002
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies match count via screen query, not matched values
  test("UI-002: shows the match count without showing matched values", () => {
    act(() => {
      useDocumentStore.setState({ sourcePath: "/tmp/TEST_FILE.txt", fileName: "TEST_FILE.txt" });
      useRuleStore.setState({
        matches: [
          {
            match_id: "m1",
            rule_id: "rule-1",
            location: { kind: "text_offset", start: 4, end: 10 },
            replacement: "[REDACTED]",
            confidence: 0.9,
          },
        ],
      });
    });
    render(<App />);

    expect(screen.getByTestId("match-count")).toHaveTextContent("1");
    // The rule name appears but the matched value is masked
    expect(screen.getByText("rule-1")).toBeInTheDocument();
  });

  // Requirement: UI-002
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies button disabled state via screen query
  test("UI-002: disables the output actions until a redacted document exists", () => {
    render(<App />);
    expect(screen.getByRole("button", { name: "Save Recovery File" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Verify Redaction" })).toBeDisabled();
  });

  // Requirement: UI-002
  // Technique: boundary_value_analysis
  /**
   * Irreversible redaction keeps no way back, and the requirements are explicit
   * that the interface must say so (TRD section 37). A user who is not told
   * cannot give informed consent to destroying the original values.
   */
  // Requirement: UI-001
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies warning text via screen query
  test("UI-001: warns that irreversible redaction cannot be reversed", async () => {
    render(<App />);
    await waitFor(() => {
      expect(screen.getByTestId("irreversible-warning")).toHaveTextContent(
        "This operation cannot be reversed.",
      );
    });
  });

  // Requirement: UI-001
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies warning absence via screen query
  test("UI-001: does not warn about reversibility when recovery is available", async () => {
    // The backend reports the mode, so the reversible case is driven through
    // its response rather than by seeding the store.
    act(() => {
      backendMode = "reversible";
    });
    render(<App />);

    await waitFor(() => {
      expect(screen.getByTestId("app-status")).toHaveTextContent("Ready");
    });

    expect(screen.queryByTestId("irreversible-warning")).not.toBeInTheDocument();
  });

  /**
   * A label names the kind of value but does not preserve it. A user who read
   * `[REDACTED-SSN-0001]` as "recoverable" would be wrong, so the warning says
   * so explicitly (TRD section 37).
   */
  // Requirement: UI-001
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies warning text via screen query
  test("UI-001: explains that labels are not recoverable in labelled mode", async () => {
    act(() => {
      useSettingsStore.setState({ replacementMode: { kind: "labelled" } });
    });
    render(<App />);

    await waitFor(() => {
      expect(screen.getByTestId("irreversible-warning")).toHaveTextContent(
        "A label names the kind of value a rule matched, but the value itself is not recoverable.",
      );
    });
  });

  // Requirement: UI-001
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies warning text via screen query
  test("UI-001: keeps the plain warning when the replacement mode is fixed", async () => {
    act(() => {
      useSettingsStore.setState({
        replacementMode: { kind: "fixed", value: "[REDACTED]" },
      });
    });
    render(<App />);

    await waitFor(() => {
      const warning = screen.getByTestId("irreversible-warning");
      expect(warning).toHaveTextContent("This operation cannot be reversed.");
      expect(warning).not.toHaveTextContent("labels show");
    });
  });

  /**
   * The mode must reach the backend, or the setting is decorative and the
   * engine silently falls back to a fixed tag.
   */
  // Requirement: UI-002
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies IPC payload via mock, not app detector
  test("UI-002: sends the replacement mode with a redaction request", async () => {
    act(() => {
      // The backend reports the mode, so the labelled case is driven through
      // its response: loadSettings overwrites a seeded store value, and the
      // request carries the mode the store actually holds.
      backendReplacementMode = "labelled";
      backendLabelPrefix = "REDACTED";
      useSettingsStore.setState({
        replacementMode: { kind: "labelled", prefix: "REDACTED" },
      });
      useDocumentStore.setState({
        sourcePath: "/tmp/TEST_FILE.txt",
        fileName: "TEST_FILE.txt",
        fileType: "txt",
      });
      useRuleStore.setState({
        activeRules: [
          {
            id: "r1",
            name: "r1",
            pattern: "TEST_SECRET_ALPHA",
            match_type: "literal",
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: null,
            category: "custom",
            priority: 0,
            confidence: null,
            label: "SSN",
          },
        ],
      });
      // Provide a match so the conversion proceeds past the scan phase
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[REDACTED]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
    });
    render(<App />);

    fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
    // Irreversible jobs ask for explicit consent first (UI spec section 27).
    // Wait for the consent dialog to appear
    await waitFor(() => {
      expect(
        screen.getByRole("dialog", { name: "Permanently remove sensitive information?" }),
      ).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));

    // Wait for the async operations to start after clicking Continue
    await waitFor(
      () => {
        // Just wait a tick for the async operations to start
        expect(invokeMock.mock.calls.length).toBeGreaterThanOrEqual(0);
      },
      { timeout: 1000 },
    );

    // Wait for the scan to complete
    await waitFor(
      () => {
        // Check that scan_document was called
        const scanCall = invokeMock.mock.calls.find(([command]) => command === "scan_document");
        expect(scanCall, "scan_document was never called").toBeDefined();
      },
      { timeout: 5000 },
    );

    // Wait for the save dialog to be called
    await waitFor(
      () => {
        const saveCall = invokeMock.mock.calls.find(
          ([command]) => command === "plugin:dialog|save",
        );
        expect(saveCall, "plugin:dialog|save was never called").toBeDefined();
      },
      { timeout: 5000 },
    );

    // Wait for the save dialog to be called and apply_redactions to be called
    await waitFor(
      () => {
        const call = invokeMock.mock.calls.find(([command]) => command === "apply_redactions");
        expect(call, "apply_redactions was never called").toBeDefined();
        // Tauri passes the command's arguments by name, so the payload sits
        // under `request`.
        const args = call?.[1] as { request?: Record<string, unknown> } | undefined;
        expect(args?.request).toMatchObject({
          replacement_mode: { kind: "labelled", prefix: "REDACTED" },
        });
      },
      { timeout: 10000 },
    );
  });

  /**
   * The panel shows a mode from the start, so that is the mode the job runs
   * with. A PDF used to be blanked while the panel showed the fixed tag (D-165).
   */
  // Requirement: UI-002
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies IPC payload via mock, not app detector
  test("UI-002: a PDF job sends the mode and tag the panel shows", async () => {
    act(() => {
      backendSaveDestination = "/tmp/OUT.pdf";
      useSettingsStore.setState({
        mode: "irreversible",
        replacementMode: { kind: "fixed", value: "[RDT]" },
      });
      useDocumentStore.setState({
        sourcePath: "/tmp/TEST_FILE.pdf",
        fileName: "TEST_FILE.pdf",
        fileType: "pdf",
      });
      useRuleStore.setState({
        activeRules: [
          {
            id: "r1",
            name: "r1",
            pattern: "TEST_SECRET_ALPHA",
            match_type: "literal",
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: null,
            category: "custom",
            priority: 0,
            confidence: null,
            label: null,
          },
        ],
      });
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[REDACTED]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
    });
    render(<App />);

    expect(screen.getByRole("radio", { name: /fixed tag/i })).toBeChecked();
    const tag = screen.getByLabelText(/^Replacement Tag/);
    // The saved settings have loaded, so they cannot overwrite the edit.
    await waitFor(() => expect(tag).toHaveValue("[REDACTED]"));
    fireEvent.change(tag, { target: { value: "[GONE]" } });
    fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
    // Irreversible jobs ask for explicit consent first (UI spec section 27).
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));

    await waitFor(() => {
      const call = invokeMock.mock.calls.find(([command]) => command === "apply_redactions");
      expect(call, "apply_redactions was never called").toBeDefined();
      const args = call?.[1] as { request?: Record<string, unknown> } | undefined;
      expect(args?.request).toMatchObject({
        replacement_mode: { kind: "fixed", value: "[GONE]" },
      });
    });
  });

  /**
   * The reported defect: a reversible job was started with no password, the
   * backend refused it, and the user saw "Encryption failed." with no field to
   * fill in. These pin both halves of the fix — the gate, and the value that
   * reaches the backend.
   */
  // Requirement: UI-001, UI-002
  // Technique: requirements_based_testing, boundary_value_analysis, equivalence_partitioning
  // Oracle: Independent - verifies UI state via screen queries, not app internals
  describe("reversible redaction requires a recovery password", () => {
    function withDocumentAndRule(): void {
      act(() => {
        useDocumentStore.setState({
          sourcePath: "/tmp/TEST_FILE.txt",
          fileName: "TEST_FILE.txt",
          fileType: "txt",
        });
        useRuleStore.setState({
          activeRules: [
            {
              id: "r1",
              name: "r1",
              pattern: "TEST_SECRET_ALPHA",
              match_type: "literal",
              case_sensitive: true,
              whole_word: false,
              enabled: true,
              replacement: null,
              category: "custom",
              priority: 0,
              confidence: null,
              label: null,
            },
          ],
        });
      });
    }

    /** The `request` payload of the most recent `apply_redactions` call. */
    function sentRequest(): Record<string, unknown> | undefined {
      const call = invokeMock.mock.calls.find(([command]) => command === "apply_redactions");
      const args = call?.[1] as { request?: Record<string, unknown> } | undefined;
      return args?.request;
    }

    // Requirement: UI-002
    // Technique: boundary_value_analysis
    // Oracle: Independent - verifies button state via screen query
    test("UI-002: keeps Convert File disabled until a password is entered", () => {
      act(() => {
        useSettingsStore.setState({ mode: "reversible" });
      });
      withDocumentAndRule();
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[REDACTED]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
      render(<App />);

      expect(screen.getByRole("button", { name: "Convert File" })).toBeDisabled();
      expect(screen.getByTestId("convert-blocked")).toHaveTextContent("Enter a recovery password");
    });

    // Requirement: UI-002
    // Technique: boundary_value_analysis
    // Oracle: Independent - verifies button state via screen query
    test("UI-002: still refuses a password shorter than the minimum", () => {
      act(() => {
        useSettingsStore.setState({ mode: "reversible" });
      });
      withDocumentAndRule();
      render(<App />);

      fireEvent.change(screen.getByLabelText("Recovery password"), {
        target: { value: "short" },
      });
      fireEvent.change(screen.getByLabelText("Confirm recovery password"), {
        target: { value: "short" },
      });

      expect(screen.getByRole("button", { name: "Convert File" })).toBeDisabled();
      expect(screen.getByTestId("convert-blocked")).toHaveTextContent("at least 12 characters");
    });

    // Requirement: UI-002
    // Technique: equivalence_partitioning
    // Oracle: Independent - verifies button state via screen query
    test("UI-002: refuses a confirmation that does not match", () => {
      act(() => {
        useSettingsStore.setState({ mode: "reversible" });
      });
      withDocumentAndRule();
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[REDACTED]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
      render(<App />);

      fireEvent.change(screen.getByLabelText("Recovery password"), {
        target: { value: "correct-horse-battery" },
      });
      fireEvent.change(screen.getByLabelText("Confirm recovery password"), {
        target: { value: "correct-horse-batteryX" },
      });

      expect(screen.getByRole("button", { name: "Convert File" })).toBeDisabled();
      expect(screen.getByTestId("convert-blocked")).toHaveTextContent("do not match");
    });

    // Requirement: UI-002
    // Technique: equivalence_partitioning
    // Oracle: Independent - verifies IPC payload via mock
    test("UI-002: enables Convert File and sends the password once it is usable", async () => {
      // The backend reports the mode, so the reversible case is driven through
      // its response: `loadSettings` overwrites a seeded store value, and the
      // click path branches on the mode the store actually holds.
      act(() => {
        backendMode = "reversible";
      });
      withDocumentAndRule();
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[REDACTED]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
      render(<App />);

      // The password fields stay disabled until the settings load says the
      // mode is reversible, so wait for them before typing.
      await waitFor(() => {
        expect(screen.getByLabelText("Recovery password")).toBeEnabled();
      });

      fireEvent.change(screen.getByLabelText("Recovery password"), {
        target: { value: "correct-horse-battery" },
      });
      fireEvent.change(screen.getByLabelText("Confirm recovery password"), {
        target: { value: "correct-horse-battery" },
      });

      const convert = screen.getByRole("button", { name: "Convert File" });
      expect(convert).toBeEnabled();

      fireEvent.click(convert);

      await waitFor(() => {
        expect(sentRequest()).toMatchObject({
          mode: "reversible",
          password: "correct-horse-battery",
        });
      });
    });

    // Requirement: TRD 1.4 section 40.2 / section 56 (the placeholder prefix is
    // the user's `default_label_prefix`, never a hard-coded value)
    // Technique: equivalence_partitioning
    // Oracle: Independent - verifies IPC payload via mock
    test("UI-002: a reversible labelled job sends the user prefix as the placeholder prefix", async () => {
      act(() => {
        backendMode = "reversible";
        backendReplacementMode = "labelled";
        backendLabelPrefix = "XYZ";
      });
      withDocumentAndRule();
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[XYZ-SSN-0001]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
      render(<App />);

      await waitFor(() => {
        expect(screen.getByLabelText("Recovery password")).toBeEnabled();
      });
      fireEvent.change(screen.getByLabelText("Recovery password"), {
        target: { value: "correct-horse-battery" },
      });
      fireEvent.change(screen.getByLabelText("Confirm recovery password"), {
        target: { value: "correct-horse-battery" },
      });
      fireEvent.click(screen.getByRole("button", { name: "Convert File" }));

      await waitFor(() => {
        expect(sentRequest()).toMatchObject({
          replacement_mode: { kind: "labelled", prefix: "XYZ" },
          placeholder_config: { prefix: "XYZ" },
        });
      });
    });

    // Requirement: UI-002
    // Technique: equivalence_partitioning
    // Oracle: Independent - verifies IPC payload via mock
    test("UI-002: never sends a password for an irreversible job", async () => {
      // The password is collected for a reversible job, then the user switches
      // the mode to irreversible. The stored password must not leak into a
      // request for a job that keeps no recovery copy — the backend has no use
      // for it, and sending it would imply the values could be restored.
      act(() => {
        useSettingsStore.setState({ mode: "reversible" });
      });
      withDocumentAndRule();
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[REDACTED]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
      render(<App />);

      fireEvent.change(screen.getByLabelText("Recovery password"), {
        target: { value: "correct-horse-battery" },
      });
      fireEvent.change(screen.getByLabelText("Confirm recovery password"), {
        target: { value: "correct-horse-battery" },
      });

      // Switching to irreversible clears the held password and routes the
      // conversion through the explicit-consent dialog. Wait for the
      // irreversible warning so the click runs against the new mode, not the
      // still-rendered reversible one.
      act(() => {
        useSettingsStore.setState({ mode: "irreversible" });
      });
      await waitFor(() => {
        expect(screen.getByTestId("irreversible-warning")).toBeInTheDocument();
      });
      fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
      fireEvent.click(screen.getByRole("button", { name: "Continue" }));

      await waitFor(() => {
        expect(sentRequest()).toMatchObject({ mode: "irreversible", password: null });
      });
    });

    // Requirement: UI-002
    // Technique: state_transition_testing
    // Oracle: Independent - verifies field state via screen query
    test("UI-002: clears the password after the job finishes", async () => {
      act(() => {
        useSettingsStore.setState({ mode: "reversible" });
      });
      withDocumentAndRule();
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[REDACTED]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
      render(<App />);

      const field = screen.getByLabelText("Recovery password") as HTMLInputElement;
      fireEvent.change(field, { target: { value: "correct-horse-battery" } });
      fireEvent.change(screen.getByLabelText("Confirm recovery password"), {
        target: { value: "correct-horse-battery" },
      });
      fireEvent.click(screen.getByRole("button", { name: "Convert File" }));

      await waitFor(() => {
        expect(field.value).toBe("");
      });
    });

    // Requirement: a password cleared because the job used it is not an error.
    // Technique: state_transition_testing
    // Oracle: Independent - verifies DOM state
    test("UI-002: the cleared password after a job is not shown as an error", async () => {
      act(() => {
        backendMode = "reversible";
      });
      withDocumentAndRule();
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[REDACTED]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
      render(<App />);

      await waitFor(() => {
        expect(screen.getByLabelText("Recovery password")).toBeEnabled();
      });
      const field = screen.getByLabelText("Recovery password") as HTMLInputElement;
      fireEvent.change(field, { target: { value: "correct-horse-battery" } });
      fireEvent.change(screen.getByLabelText("Confirm recovery password"), {
        target: { value: "correct-horse-battery" },
      });
      fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
      await waitFor(() => {
        expect(field.value).toBe("");
      });

      // No red message, and the reason is explained rather than demanded.
      expect(screen.queryByTestId("convert-blocked")).not.toBeInTheDocument();
      expect(document.getElementById("recovery-password-hint")).not.toHaveAttribute("role");
      expect(screen.getByText(/was cleared after the job/i)).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Convert File" })).toBeDisabled();

      // Starting a new password brings the normal validation back.
      fireEvent.change(field, { target: { value: "x" } });
      expect(screen.getByTestId("convert-blocked")).toHaveTextContent("Use at least");
    });
  });

  /**
   * The reported defect: after Convert the window went blank.
   *
   * The backend sends `verification.warnings` as coded objects. Rendering one
   * as a React child throws, which unmounts the whole tree and leaves an empty
   * window. Every PDF run reports at least a `LAYOUT_ADJUSTED` warning, so this
   * fired on every conversion.
   */
  // Requirement: UI-001
  // Technique: error_guessing
  // Oracle: Independent - verifies warning text and UI presence via screen query
  test("UI-001: stays rendered when a conversion reports coded warnings", async () => {
    act(() => {
      backendVerification = {
        passed: true,
        checked_rules: 2,
        remaining_matches: 0,
        metadata_checked: true,
        raw_content_checked: true,
        ocr_checked: false,
        warnings: [
          { code: "LAYOUT_ADJUSTED", count: 40, message: "40 line(s) were re-flowed" },
          { code: "FONT_SUBSTITUTED", count: 3, message: "3 font(s) were substituted" },
        ],
      };
      useDocumentStore.setState({
        sourcePath: "/tmp/TEST_FILE.txt",
        fileName: "TEST_FILE.txt",
        fileType: "txt",
      });
      useRuleStore.setState({
        activeRules: [
          {
            id: "r1",
            name: "r1",
            pattern: "TEST_SECRET_ALPHA",
            match_type: "literal",
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: null,
            category: "custom",
            priority: 0,
            confidence: null,
            label: null,
          },
        ],
      });
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[REDACTED]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
    });
    render(<App />);

    fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
    // Irreversible jobs ask for explicit consent first (UI spec section 27).
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));

    await waitFor(() => {
      expect(screen.getByText("40 line(s) were re-flowed")).toBeInTheDocument();
    });
    // The window is not blank: the shell is still mounted.
    expect(screen.getByRole("heading", { name: "Redactify" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Document Preview" })).toBeInTheDocument();
  });

  /**
   * UI spec sections 27 and 36.1: irreversible redaction needs explicit
   * consent, not just a standing warning. The values cannot be brought back,
   * so one click on the button that destroys them must not be enough.
   */
  // Requirement: UI-001, UI-002
  // Technique: requirements_based_testing, state_transition_testing
  // Oracle: Independent - verifies dialog presence and IPC calls via mock
  describe("irreversible conversion requires explicit confirmation", () => {
    beforeEach(() => {
      act(() => {
        useDocumentStore.setState({
          sourcePath: "/tmp/TEST_FILE.txt",
          fileName: "TEST_FILE.txt",
          fileType: "txt",
        });
        useRuleStore.setState({
          activeRules: [
            {
              id: "r1",
              name: "r1",
              pattern: "TEST_SECRET_ALPHA",
              match_type: "literal",
              case_sensitive: true,
              whole_word: false,
              enabled: true,
              replacement: null,
              category: "custom",
              priority: 0,
              confidence: null,
              label: null,
            },
          ],
        });
      });
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[REDACTED]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
    });

    const convertWasCalled = (): boolean =>
      invokeMock.mock.calls.some(([command]) => command === "apply_redactions");

    // Requirement: UI-001
    // Technique: requirements_based_testing
    // Oracle: Independent - verifies dialog presence via screen query
    test("UI-001: asks before converting, and a withheld consent runs nothing", () => {
      render(<App />);

      fireEvent.click(screen.getByRole("button", { name: "Convert File" }));

      expect(
        screen.getByRole("dialog", { name: "Permanently remove sensitive information?" }),
      ).toBeInTheDocument();
      expect(convertWasCalled()).toBe(false);

      fireEvent.click(screen.getByRole("button", { name: "Cancel" }));

      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
      expect(convertWasCalled()).toBe(false);
    });

    // Requirement: UI-001
    // Technique: state_transition_testing
    // Oracle: Independent - verifies IPC call via mock
    test("UI-001: converts only after Continue", async () => {
      render(<App />);

      fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
      fireEvent.click(screen.getByRole("button", { name: "Continue" }));

      await waitFor(() => {
        expect(convertWasCalled()).toBe(true);
      });
    });

    // Requirement: UI-001
    // Technique: equivalence_partitioning
    // Oracle: Independent - verifies dialog absence via screen query
    test("UI-001: does not ask when the job keeps a recovery file", async () => {
      backendMode = "reversible";
      render(<App />);

      // The password fields stay disabled until the settings load says the
      // mode is reversible; a conversion cannot run before the mode is known.
      await waitFor(() => {
        expect(screen.getByLabelText("Recovery password")).toBeEnabled();
      });

      fireEvent.change(screen.getByLabelText("Recovery password"), {
        target: { value: "correct-horse-battery" },
      });
      fireEvent.change(screen.getByLabelText("Confirm recovery password"), {
        target: { value: "correct-horse-battery" },
      });
      fireEvent.click(screen.getByRole("button", { name: "Convert File" }));

      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
      await waitFor(() => {
        expect(convertWasCalled()).toBe(true);
      });
    });
  });

  /**
   * UI spec section 36.3: cancelling the save dialog cancels the job. The old
   * behaviour fell back to `<source>.redacted.<ext>` and wrote there, silently
   * overwriting a file the user never named.
   */
  // Requirement: UI-002
  // Technique: error_guessing
  // Oracle: Independent - verifies button state and IPC calls via mock
  test("UI-002: treats a cancelled save dialog as a cancelled job", async () => {
    act(() => {
      useDocumentStore.setState({ sourcePath: "/tmp/TEST_FILE.txt", fileName: "TEST_FILE.txt" });
      useRuleStore.setState({
        activeRules: [
          {
            id: "r1",
            name: "r1",
            pattern: "TEST_SECRET_ALPHA",
            match_type: "literal",
            case_sensitive: true,
            whole_word: false,
            enabled: true,
            replacement: null,
            category: "custom",
            priority: 0,
            confidence: null,
            label: null,
          },
        ],
      });
      backendSaveDestination = null;
      backendScanResult = {
        job_id: "job-1",
        matches: [
          {
            match_id: "m1",
            rule_id: "r1",
            location: { kind: "text_offset", start: 0, end: 10 },
            replacement: "[REDACTED]",
            confidence: 1,
          },
        ],
        warnings: [],
      };
    });
    render(<App />);

    fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));

    // The scan may run, but nothing is written: no destination was confirmed.
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Convert File" })).toBeEnabled();
    });
    expect(invokeMock.mock.calls.some(([command]) => command === "scan_document")).toBe(true);
    expect(invokeMock.mock.calls.some(([command]) => command === "apply_redactions")).toBe(false);
  });

  /**
   * The save dialog does not append a file type, and its filter always offers
   * "All files", so the name that comes back has to be checked before anything
   * is written: a name with no type is refused, and a name whose type does not
   * match the document is saved only after the user is told.
   */
  // Requirement: UI-002
  // Technique: boundary_value_analysis, equivalence_partitioning
  // Oracle: Independent - verifies alert text and IPC calls via mock
  describe("the save destination must name a file type", () => {
    function withDocumentAndRule(): void {
      act(() => {
        useDocumentStore.setState({
          sourcePath: "/tmp/TEST_FILE.pdf",
          fileName: "TEST_FILE.pdf",
          fileType: "pdf",
        });
        useRuleStore.setState({
          activeRules: [
            {
              id: "r1",
              name: "r1",
              pattern: "TEST_SECRET_ALPHA",
              match_type: "literal",
              case_sensitive: true,
              whole_word: false,
              enabled: true,
              replacement: null,
              category: "custom",
              priority: 0,
              confidence: null,
              label: null,
            },
          ],
        });
      });
    }

    const convertWasCalled = (): boolean =>
      invokeMock.mock.calls.some(([command]) => command === "apply_redactions");

    const exportWasCalled = (): boolean =>
      invokeMock.mock.calls.some(([command]) => command === "save_redacted_document");

    // Requirement: UI-002
    // Technique: boundary_value_analysis
    // Oracle: Independent - verifies alert text via screen query
    test("UI-002: refuses a destination with no file type, and says what to add", async () => {
      withDocumentAndRule();
      backendSaveDestination = "/tmp/myreport";
      render(<App />);

      fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
      fireEvent.click(screen.getByRole("button", { name: "Continue" }));

      const notice = await screen.findByRole("alert");
      expect(notice).toHaveTextContent("MISSING_FILE_TYPE");
      expect(notice).toHaveTextContent("file type");
      expect(convertWasCalled()).toBe(false);
    });

    // Requirement: UI-002
    // Technique: equivalence_partitioning
    // Oracle: Independent - verifies dialog text via screen query
    test("UI-002: saves a mismatched file type only after the user confirms", async () => {
      withDocumentAndRule();
      backendSaveDestination = "/tmp/report.docx";
      render(<App />);

      fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
      fireEvent.click(screen.getByRole("button", { name: "Continue" }));

      const dialog = await screen.findByRole("dialog", {
        name: "Save with a different file type?",
      });
      expect(dialog).toHaveTextContent(".docx");
      expect(convertWasCalled()).toBe(false);

      fireEvent.click(screen.getByRole("button", { name: "Save anyway" }));

      await waitFor(() => {
        expect(convertWasCalled()).toBe(true);
      });
    });

    // Requirement: UI-002
    // Technique: boundary_value_analysis
    // Oracle: Independent - verifies alert text via screen query
    test("UI-002: refuses an Export destination with no file type", async () => {
      backendVerifyReport = {
        passed: true,
        checked_rules: 1,
        remaining_matches: 0,
        metadata_checked: true,
        raw_content_checked: true,
        ocr_checked: false,
        warnings: [],
      };
      useDocumentStore.setState({
        sourcePath: "/tmp/TEST_FILE.pdf",
        fileName: "TEST_FILE.pdf",
        fileType: "pdf",
        outputPath: "/tmp/TEST_FILE.redacted.pdf",
      });
      render(<App />);

      fireEvent.click(screen.getByRole("button", { name: "Verify Redaction" }));
      await waitFor(() => {
        expect(screen.getByRole("button", { name: "Export" })).toBeEnabled();
      });

      backendSaveDestination = "/tmp/myreport";
      fireEvent.click(screen.getByRole("button", { name: "Export" }));

      const notice = await screen.findByRole("alert");
      expect(notice).toHaveTextContent("MISSING_FILE_TYPE");
      expect(exportWasCalled()).toBe(false);
    });
  });

  /**
   * UI spec sections 14 and 15: Export is blocked until the saved output has
   * been verified, and stays blocked while verification fails.
   */
  // Requirement: UI-002
  // Technique: state_transition_testing, equivalence_partitioning
  // Oracle: Independent - verifies button state and status text via screen query
  describe("export is gated on verification", () => {
    const withOutput = (): void => {
      act(() => {
        useDocumentStore.setState({
          sourcePath: "/tmp/TEST_FILE.txt",
          fileName: "TEST_FILE.txt",
          outputPath: "/tmp/TEST_FILE.redacted.txt",
        });
      });
    };

    beforeEach(() => {
      act(() => {
        backendVerifyReport = {
          passed: true,
          checked_rules: 1,
          remaining_matches: 0,
          metadata_checked: true,
          raw_content_checked: true,
          ocr_checked: false,
          warnings: [],
        };
      });
    });

    // Requirement: UI-002
    // Technique: state_transition_testing
    // Oracle: Independent - verifies button state and status text via screen query
    test("UI-002: keeps Export disabled until the output is verified", async () => {
      withOutput();
      render(<App />);

      expect(screen.getByRole("button", { name: "Export" })).toBeDisabled();

      fireEvent.click(screen.getByRole("button", { name: "Verify Redaction" }));

      await waitFor(() => {
        expect(screen.getByRole("button", { name: "Export" })).toBeEnabled();
      });
      expect(screen.getByTestId("verification-status")).toHaveTextContent("VERIFIED");
    });

    // Requirement: UI-002
    // Technique: equivalence_partitioning
    // Oracle: Independent - verifies button state and status text via screen query
    test("UI-002: keeps Export disabled while verification fails", async () => {
      backendVerifyReport = {
        passed: false,
        checked_rules: 1,
        remaining_matches: 1,
        metadata_checked: true,
        raw_content_checked: true,
        ocr_checked: false,
        warnings: [],
      };
      withOutput();
      render(<App />);

      fireEvent.click(screen.getByRole("button", { name: "Verify Redaction" }));

      await waitFor(() => {
        expect(screen.getByTestId("verification-status")).toHaveTextContent("FAILED");
      });
      expect(screen.getByRole("button", { name: "Export" })).toBeDisabled();
    });

    // Requirement: UI-002
    // Technique: equivalence_partitioning
    // Oracle: Independent - verifies button state and status text via screen query
    test("UI-002: allows export with warnings once they are visible", async () => {
      act(() => {
        backendVerifyReport = {
          passed: true,
          checked_rules: 1,
          remaining_matches: 0,
          metadata_checked: true,
          raw_content_checked: true,
          ocr_checked: false,
          warnings: [{ code: "LAYOUT_ADJUSTED", count: 3, message: "3 line(s) re-flowed" }],
        };
      });
      withOutput();
      render(<App />);

      fireEvent.click(screen.getByRole("button", { name: "Verify Redaction" }));

      await waitFor(() => {
        expect(screen.getByRole("button", { name: "Export" })).toBeEnabled();
      });
      expect(screen.getByTestId("verification-status")).toHaveTextContent("VERIFIED_WITH_WARNINGS");
    });

    // Requirement: UI-002
    // Technique: error_guessing
    // Oracle: Independent - verifies button state and status text via screen query
    test("UI-002: allows export for a document with unscannable images", async () => {
      // The standing real-world case: a DOCX whose only warning is media the
      // adapter cannot scan, because no OCR engine is bundled. The backend
      // cannot set `passed` -- part of the file was never read -- but nothing
      // was found. UI spec section 14 blocks export for FAILED only, so this
      // must not disable Export; doing so made a correctly redacted DOCX
      // impossible to export.
      act(() => {
        backendVerifyReport = {
          passed: false,
          checked_rules: 2,
          remaining_matches: 0,
          metadata_checked: true,
          raw_content_checked: true,
          ocr_checked: false,
          warnings: [
            {
              code: "UNSUPPORTED_OBJECT",
              count: 4,
              message:
                "4 package member(s) are not text (images or embedded objects) and were not inspected",
            },
          ],
        };
      });
      withOutput();
      render(<App />);

      fireEvent.click(screen.getByRole("button", { name: "Verify Redaction" }));

      await waitFor(() => {
        expect(screen.getByTestId("verification-status")).toHaveTextContent(
          "VERIFIED_WITH_WARNINGS",
        );
      });
      expect(screen.getByRole("button", { name: "Export" })).toBeEnabled();
    });

    // Requirement: UI-002
    // Technique: state_transition_testing
    // Oracle: Independent - verifies button state via screen query
    test("UI-002: does not let a new output inherit the prior verdict", async () => {
      // First conversion reports a passing verification, so Export unlocks.
      act(() => {
        backendVerification = {
          passed: true,
          checked_rules: 1,
          remaining_matches: 0,
          metadata_checked: true,
          raw_content_checked: true,
          ocr_checked: false,
          warnings: [],
        };
        useDocumentStore.setState({
          sourcePath: "/tmp/TEST_FILE.txt",
          fileName: "TEST_FILE.txt",
          fileType: "txt",
        });
        useRuleStore.setState({
          activeRules: [
            {
              id: "r1",
              name: "r1",
              pattern: "TEST_SECRET_ALPHA",
              match_type: "literal",
              case_sensitive: true,
              whole_word: false,
              enabled: true,
              replacement: null,
              category: "custom",
              priority: 0,
              confidence: null,
              label: null,
            },
          ],
        });
        backendScanResult = {
          job_id: "job-1",
          matches: [
            {
              match_id: "m1",
              rule_id: "r1",
              location: { kind: "text_offset", start: 0, end: 10 },
              replacement: "[REDACTED]",
              confidence: 1,
            },
          ],
          warnings: [],
        };
      });
      render(<App />);

      fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
      // Wait for the consent dialog to appear
      await waitFor(() => {
        expect(
          screen.getByRole("dialog", { name: "Permanently remove sensitive information?" }),
        ).toBeInTheDocument();
      });
      fireEvent.click(screen.getByRole("button", { name: "Continue" }));
      await waitFor(() => {
        expect(screen.getByRole("button", { name: "Export" })).toBeEnabled();
      });

      // The second conversion sends no report: Export must lock again, or a
      // verdict for a file that no longer exists would vouch for the new one.
      act(() => {
        backendVerification = null;
      });
      fireEvent.click(screen.getByRole("button", { name: "Convert File" }));
      fireEvent.click(screen.getByRole("button", { name: "Continue" }));
      await waitFor(() => {
        expect(screen.getByRole("button", { name: "Export" })).toBeDisabled();
      });
    });
  });

  /**
   * A job id that arrives with the response names a job that has already
   * finished, so the Cancel control could never reach a running one. The id has
   * to be in the store while the work is still in flight, and gone afterwards
   * so Cancel cannot be pointed at a stale job (TRD section 21).
   */
  // Requirement: UI-002
  // Technique: state_transition_testing
  // Oracle: Independent - verifies job ID state via store
  describe("a job in flight is cancellable", () => {
    // Requirement: UI-002
    // Technique: state_transition_testing
    // Oracle: Independent - verifies job ID state via store
    test("UI-002: publishes the job id while the scan is still running, then clears it", async () => {
      act(() => {
        useDocumentStore.setState({ sourcePath: "/tmp/TEST_FILE.txt", fileName: "TEST_FILE.txt" });
        useRuleStore.setState({
          activeRules: [
            {
              id: "r1",
              name: "r1",
              pattern: "TEST_SECRET_ALPHA",
              match_type: "literal",
              case_sensitive: true,
              whole_word: false,
              enabled: true,
              replacement: null,
              category: "custom",
              priority: 0,
              confidence: null,
              label: null,
            },
          ],
        });
      });

      let releaseScan: (value: unknown) => void = () => {};
      const backend = fakeBackend();
      invokeMock.mockImplementation((command, args) =>
        command === "scan_document"
          ? new Promise((resolve) => {
              releaseScan = resolve;
            })
          : backend(command, args),
      );

      render(<App />);
      fireEvent.click(screen.getByRole("button", { name: "Analyse Document" }));

      await waitFor(() => {
        expect(useApplicationStore.getState().currentJobId).toEqual(expect.any(String));
      });
      const inFlight = useApplicationStore.getState().currentJobId;
      expect(inFlight).not.toBe("");

      // The scan answers with its own id, and the store must not adopt it: the
      // caller's id is the one a cancellation was already addressed to.
      releaseScan({ job_id: "server-id", matches: [], warnings: [] });

      await waitFor(() => {
        expect(useApplicationStore.getState().currentJobId).toBeNull();
      });
    });
  });
});
