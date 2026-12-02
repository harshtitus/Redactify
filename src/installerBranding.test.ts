/**
 * Requirement: the installer carries the application's own icon and artwork,
 * not the installer toolkit's generic ones.
 * Technique: requirements_based_testing
 * Oracle: Independent - reads the bundle configuration and the image files
 * Synthetic data: none
 */
const fileSystemModule = 'node:fs';
const { readFileSync, existsSync } = (await import(fileSystemModule)) as {
  readFileSync: (path: string, encoding?: string) => string | Uint8Array;
  existsSync: (path: string) => boolean;
};

const config = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8') as string);
const nsis = config.bundle.windows.nsis;

test('the installer uses the application icon', () => {
  expect(config.bundle.icon).toContain(nsis.installerIcon);
});

test.each([
  ['sidebarImage', 164, 314],
  ['headerImage', 150, 57],
])('%s exists and is a %ix%i bitmap', (key, width, height) => {
  const path = `src-tauri/${nsis[key]}`;
  expect(existsSync(path)).toBe(true);
  const bytes = readFileSync(path) as Uint8Array;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  expect(String.fromCharCode(bytes[0] as number, bytes[1] as number)).toBe('BM');
  expect(view.getInt32(18, true)).toBe(width);
  expect(Math.abs(view.getInt32(22, true))).toBe(height);
});



test('the installer continues to the Finish page once the install succeeds', () => {
  expect(nsis.installerHooks).toBe('windows/hooks.nsh');
  const hook = readFileSync(`src-tauri/${nsis.installerHooks}`, 'utf8') as string;
  expect(hook).toMatch(/!macro NSIS_HOOK_POSTINSTALL[\s\S]*SetAutoClose true[\s\S]*!macroend/);
});
export {};
