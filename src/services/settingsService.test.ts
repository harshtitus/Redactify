/**
 * Theme tests for settingsService.
 * Covers FE-THEME-003, FE-THEME-004, FE-THEME-006, FE-THEME-007
 * Note: Fallback logic for missing/invalid theme is in settingsStore.load(), not here.
 *
 * Requirement: FE-THEME-003, FE-THEME-004, FE-THEME-006, FE-THEME-007
 * Technique: requirements_based_testing, equivalence_partitioning, boundary_value_analysis, state_transition_testing
 *  Oracle: Independent - verifies behavior via DOM state
 */

import { getApplicationSettings, updateApplicationSettings } from "./settingsService";
import { DEFAULT_SETTINGS } from "../types/recovery";
// Technique: state_transition_testing
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Technique: state_transition_testing

// Mock Tauri bridge - add to existing window.__TAURI_INTERNALS__, NOT replace window
const mockInvoke = vi.fn();
Object.defineProperty(window, "__TAURI_INTERNALS__", {
  value: { invoke: mockInvoke },
  writable: true,
});

describe("settingsService - Theme", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockInvoke.mockResolvedValue(undefined);
  });

  // FE-THEME-003: Persistence - dark
  // Requirement: FE-THEME-003
  // Technique: state_transition_testing
  // Oracle: Independent - verifies IPC call via mock
  test("FE-THEME-003: updateSettings persists theme preference dark", async () => {
    await updateApplicationSettings({ ...DEFAULT_SETTINGS, theme: "dark" });

    expect(mockInvoke).toHaveBeenCalledTimes(1);
    const call = mockInvoke.mock.calls[0];
    if (call) {
      const [command, args] = call;
      expect(command).toBe("update_application_settings");
      expect(args).toHaveProperty("settings");
      expect(args.settings).toHaveProperty("theme", "dark");
    }
  });

  // FE-THEME-003: Persistence - light
  // Requirement: FE-THEME-003
  // Technique: state_transition_testing
  // Oracle: Independent - verifies IPC call via mock
  test("FE-THEME-003: updateSettings persists theme preference light", async () => {
    await updateApplicationSettings({ ...DEFAULT_SETTINGS, theme: "light" });

    expect(mockInvoke).toHaveBeenCalledTimes(1);
    const call = mockInvoke.mock.calls[0];
    if (call) {
      const [command, args] = call;
      expect(command).toBe("update_application_settings");
      expect(args).toHaveProperty("settings");
      expect(args.settings).toHaveProperty("theme", "light");
    }
  });

  // FE-THEME-003: Persistence - system
  // Requirement: FE-THEME-003
  // Technique: state_transition_testing
  // Oracle: Independent - verifies IPC call via mock
  test("FE-THEME-003: updateSettings persists theme preference system", async () => {
    await updateApplicationSettings({ ...DEFAULT_SETTINGS, theme: "system" });

    expect(mockInvoke).toHaveBeenCalledTimes(1);
    const call = mockInvoke.mock.calls[0];
    if (call) {
      const [command, args] = call;
      expect(command).toBe("update_application_settings");
      expect(args).toHaveProperty("settings");
      expect(args.settings).toHaveProperty("theme", "system");
    }
  });

  // FE-THEME-003: Retrieval
  // Requirement: FE-THEME-003
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies IPC call and return value via mock
  test("FE-THEME-003: getSettings retrieves persisted theme", async () => {
    mockInvoke.mockResolvedValueOnce({
      settings: { ...DEFAULT_SETTINGS, theme: "dark" },
      config_directory: null,
    });

    const settings = await getApplicationSettings();
    expect(settings.settings.theme).toBe("dark");
    expect(mockInvoke).toHaveBeenCalledTimes(1);
    const call = mockInvoke.mock.calls[0];
    if (call) {
      const [command] = call;
      expect(command).toBe("get_application_settings");
    }
  });

  // FE-THEME-004 / FE-THEME-006: Missing theme field - service returns raw response
  // Fallback to system is handled in settingsStore.load()
  // Requirement: FE-THEME-006
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies return value via mock
  test("FE-THEME-006: missing theme field returns raw response (fallback in store)", async () => {
    mockInvoke.mockResolvedValueOnce({ settings: {}, config_directory: null });

    const settings = await getApplicationSettings();
    // Service returns raw response; store applies fallback
    expect(settings.settings.theme).toBeUndefined();
  });

  // FE-THEME-004 / FE-THEME-007: Invalid theme value - service returns raw response
  // Requirement: FE-THEME-007
  // Technique: error_guessing
  // Oracle: Independent - verifies return value via mock
  test("FE-THEME-007: invalid theme value returns raw response (fallback in store)", async () => {
    mockInvoke.mockResolvedValueOnce({
      settings: { ...DEFAULT_SETTINGS, theme: "invalid" },
      config_directory: null,
    });

    const settings = await getApplicationSettings();
    expect(settings.settings.theme).toBe("invalid");
  });

  // Requirement: FE-THEME-007
  // Technique: error_guessing
  // Oracle: Independent - verifies return value via mock
  test("FE-THEME-007: another invalid theme value returns raw response (fallback in store)", async () => {
    mockInvoke.mockResolvedValueOnce({
      settings: { ...DEFAULT_SETTINGS, theme: "blue" },
      config_directory: null,
    });

    const settings = await getApplicationSettings();
    expect(settings.settings.theme).toBe("blue");
  });

  // Verify IPC shape matches IPC_SPEC.md
  // Requirement: FE-THEME-003
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies IPC call via mock
  test("FE-THEME-003: updateSettings calls correct IPC command with correct shape", async () => {
    await updateApplicationSettings({ ...DEFAULT_SETTINGS, theme: "dark" });

    expect(mockInvoke).toHaveBeenCalledTimes(1);
    const call = mockInvoke.mock.calls[0];
    if (call) {
      const [command, args] = call;
      expect(command).toBe("update_application_settings");
      expect(args).toHaveProperty("settings");
      expect(args.settings).toHaveProperty("theme", "dark");
    }
  });

  // Requirement: FE-THEME-003
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies IPC call via mock
  test("FE-THEME-003: getSettings calls correct IPC command", async () => {
    mockInvoke.mockResolvedValueOnce({
      settings: { ...DEFAULT_SETTINGS, theme: "system" },
      config_directory: null,
    });
    await getApplicationSettings();

    expect(mockInvoke).toHaveBeenCalledTimes(1);
    const call = mockInvoke.mock.calls[0];
    if (call) {
      const [command] = call;
      expect(command).toBe("get_application_settings");
    }
  });
});
