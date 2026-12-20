// Requirement: TRD §6.2.6 (accessibility and contrast).
import { fireEvent, render, screen } from "@testing-library/react";

import { RedactionPanel } from "./RedactionPanel";

// Vitest replaces CSS imports with empty strings, so load the real stylesheet.
const fileSystemModule = "node:fs";
const { readFileSync } = (await import(fileSystemModule)) as {
  readFileSync: (path: string, encoding: string) => string;
};
const appStyles = readFileSync("src/styles/app.css", "utf8");

function luminance(color: string): number {
  const channels = color
    .match(/[\d.]+/g)
    ?.slice(0, 3)
    .map(Number);
  if (channels?.length !== 3) throw new Error(`Unsupported color: ${color}`);

  const [red, green, blue] = channels.map((channel) => {
    const value = channel / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * red! + 0.7152 * green! + 0.0722 * blue!;
}

function contrastRatio(foreground: string, background: string): number {
  const lighter = Math.max(luminance(foreground), luminance(background));
  const darker = Math.min(luminance(foreground), luminance(background));
  return (lighter + 0.05) / (darker + 0.05);
}

function lightThemeStyles(): string {
  const rootDeclarations = appStyles.match(/:root\s*\{([^}]*)\}/)?.[1] ?? "";
  const variables = new Map<string, string>(
    [...rootDeclarations.matchAll(/(--[\w-]+):\s*([^;]+);/g)].map((match) => [
      match[1]!,
      match[2]!.trim(),
    ]),
  );
  return appStyles.replace(/var\((--[\w-]+)\)/g, (reference: string, name: string) => {
    const value = variables.get(name);
    if (value === undefined) throw new Error(`Unresolved CSS variable: ${reference}`);
    return value;
  });
}

test("selected mode-card text meets WCAG AA contrast in light mode", () => {
  document.documentElement.removeAttribute("data-theme");
  const style = document.createElement("style");
  style.textContent = lightThemeStyles();
  document.head.append(style);

  try {
    render(
      <RedactionPanel
        report={null}
        onRunVerification={() => {}}
        busy={false}
        hasOutput={false}
        password=""
        confirmPassword=""
        passwordProblem={null}
        onPasswordChange={() => {}}
        onConfirmPasswordChange={() => {}}
      />,
    );

    const selectedCard = screen.getByRole("button", {
      name: /Reversible \+ Encrypted Recovery/i,
    });
    fireEvent.click(selectedCard);

    const background = getComputedStyle(selectedCard).backgroundColor;
    for (const selector of [".mt", ".md"]) {
      const text = selectedCard.querySelector(selector);
      expect(text).not.toBeNull();
      expect(contrastRatio(getComputedStyle(text!).color, background)).toBeGreaterThanOrEqual(4.5);
    }
  } finally {
    style.remove();
  }
});
