/**
 * Requirement: a warning that explains why an action is disabled (for example
 * "the file name has no file type" beside Restore Document) is shown in the
 * danger colour, not as grey helper text.
 * Technique: error_guessing
 * Oracle: Independent - reads the stylesheet text (jsdom does not apply it)
 */
const fileSystemModule = 'node:fs';
const { readFileSync } = (await import(fileSystemModule)) as {
  readFileSync: (path: string, encoding: string) => string;
};
const css = readFileSync('src/styles/app.css', 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');

/** The declarations of the first rule whose selector list contains `selector`. */
function declarationsFor(selector: string): string {
  const rules = css.split('}');
  const found = rules.find((block) => {
    const list = block.split('{')[0] ?? '';
    return list.split(',').some((part) => part.trim() === selector);
  });
  expect(found, `a rule for ${selector} must exist`).toBeDefined();
  return found!.split('{')[1] ?? '';
}

test.each(['.field__hint--problem', '.field__hint[role="alert"]'])(
  '%s is drawn in the danger colour',
  (selector) => {
    expect(declarationsFor(selector)).toMatch(/color:\s*var\(--color-danger-strong\)/);
  },
);

export {};
