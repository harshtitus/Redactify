/**
 * Application header (PRD section 9.2, UI spec section 6).
 *
 * Brand, version, subtitle, the local engine state card, and the quick theme
 * toggle (TRD section 6.2.2).
 *
 * The PRD is explicit that the indicator must reflect actual backend state and
 * must not claim "Engine Online" when the engine is unavailable, so the label is
 * derived from the store'"'"'s status and `unavailable` reads as a warning. For the
 * same reason the ready state reads "Engine Ready" rather than the mockup'"'"'s
 * "Engine Online": the engine is local, and "Online" would imply a network.
 */

import { useApplicationStore } from "../../stores/applicationStore";
import {
  effectiveTheme as resolveEffectiveTheme,
  useSettingsStore,
} from "../../stores/settingsStore";
import type { ApplicationStatus } from "../../types/common";
import { APP_VERSION } from "../../types/common";

interface StatusPresentation {
  title: string;
  hint: string;
}

const STATUS: Record<ApplicationStatus, StatusPresentation> = {
  idle: { title: "Starting…", hint: "No internet required" },
  ready: { title: "Engine Ready — Client-Side Only", hint: "No internet required" },
  processing: { title: "Processing…", hint: "Working on this device" },
  completed: { title: "Completed", hint: "No internet required" },
  error: { title: "Error", hint: "See the message above" },
  unavailable: {
    title: "Engine unavailable",
    hint: "The local engine could not be reached",
  },
};

/** Icon for the current effective theme. */
function themeIcon(effectiveTheme: "light" | "dark"): string {
  return effectiveTheme === "dark" ? "🌙" : "☀️";
}

/** Tooltip for the quick theme toggle. */
function themeToggleTooltip(
  theme: "light" | "dark" | "system",
  effectiveTheme: "light" | "dark",
): string {
  if (theme === "system") {
    return `Theme: System (currently ${effectiveTheme}). Click to switch to ${effectiveTheme === "light" ? "dark" : "light"}.`;
  }
  return `Theme: ${theme}. Click to switch to ${theme === "light" ? "dark" : "light"}.`;
}

export function Header(): JSX.Element {
  const status = useApplicationStore((state) => state.status);
  const presentation = STATUS[status];
  const theme = useSettingsStore((state) => state.theme);
  const effectiveTheme = resolveEffectiveTheme(theme);
  const setTheme = useSettingsStore((state) => state.setTheme);

  const handleQuickToggle = (): void => {
    if (effectiveTheme === "light") {
      setTheme("dark");
    } else {
      setTheme("light");
    }
  };

  return (
    <header className="header panel">
      <div className="brand">
        <span className="logo" aria-hidden="true">
          🛡
        </span>
        <div>
          <h1 className="brand-name">Redactify</h1>
          <span className="version-pill">v{APP_VERSION}</span>
          <div className="muted small">Offline document redaction & sanitisation</div>
        </div>
      </div>

      <div className="header__actions">
        <button
          type="button"
          className="theme-toggle"
          onClick={handleQuickToggle}
          aria-label={themeToggleTooltip(theme, effectiveTheme)}
          title={themeToggleTooltip(theme, effectiveTheme)}
          data-testid="theme-toggle"
        >
          <span aria-hidden="true">{themeIcon(effectiveTheme)}</span>
          <span className="theme-toggle__label">{theme === "system" ? "System" : theme}</span>
        </button>

        <div className={`engine-status engine-status--${status}`}>
          {/* `role="status"` makes a change in backend state announce itself to a
              screen reader without stealing focus. */}
          <div
            className="engine-status__title"
            role="status"
            aria-live="polite"
            data-testid="app-status"
          >
            <span className="dot" aria-hidden="true" />
            {presentation.title}
          </div>
          <div className="small muted">{presentation.hint}</div>
        </div>
      </div>
    </header>
  );
}
