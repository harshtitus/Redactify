// src/styles/modeCardHover.test.ts
/**
 * Requirement: owner change 2026-11-29: in the light theme, hovering the
 * selected Redaction Mode card must keep its text legible.
 * Technique: error_guessing
 * Oracle: Independent - reads the stylesheet text and computes WCAG 2.x
 *         contrast from the declared colours (jsdom cannot render :hover)
 *
 * The generic `.mode-card:hover` light fill outranked the selected card's dark
 * background, leaving its white text on light grey.
 */

// Vitest replaces CSS imports with empty strings, so load the real stylesheet
// (the same approach as RedactionPanel.contrast.test.tsx).
const fileSystemModule = 'node:fs';
const { readFileSync } = (await import(fileSystemModule)) as {
  readFileSync: (path: string, encoding: string) => string;
};
const css = readFileSync('src/styles/app.css', 'utf8');

function rule(selector: string): string {
  const at = css.indexOf(`${selector} {`);
  expect(at, `rule ${selector} must exist`).toBeGreaterThanOrEqual(0);
  return css.slice(at, css.indexOf('}', at));
}

function token(name: string): string {
  // The first (light theme, :root) definition.
  const match = new RegExp(`${name}:\\s*(#[0-9a-fA-F]{6})`).exec(css);
  expect(match, `token ${name}`).not.toBeNull();
  return match![1]!;
}

function luminance(hex: string): number {
  const channel = (i: number) => {
    const c = parseInt(hex.slice(1 + i * 2, 3 + i * 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(0) + 0.7152 * channel(1) + 0.0722 * channel(2);
}

function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
}

describe('selected Redaction Mode card on hover (light theme)', () => {
  test('has its own hover rule with a dark fill and white text at WCAG AA contrast', () => {
    const hover = rule('.mode-card--selected:hover:not(:disabled)');
    const background = /background:\s*var\((--[\w-]+)\)/.exec(hover);
    expect(background).not.toBeNull();
    expect(hover).toMatch(/color:\s*#ffffff/);
    expect(contrast('#ffffff', token(background![1]!))).toBeGreaterThanOrEqual(4.5);
  });

  test('comes after the generic hover rule, so it wins at equal specificity', () => {
    expect(css.indexOf('.mode-card--selected:hover:not(:disabled)')).toBeGreaterThan(
      css.indexOf('.mode-card:hover:not(:disabled)'),
    );
  });
});

export {};
