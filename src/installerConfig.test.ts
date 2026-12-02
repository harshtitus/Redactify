/**
 * Requirement: decision D-4 (re-applied by D-137): the Windows installers embed
 * the WebView2 offline installer, so installing needs no internet.
 * Technique: requirements_based_testing
 * Oracle: Independent - reads the bundle configuration file
 * Synthetic data: none
 */
// Read from disk, as `types/appVersion.test.ts` does.
const fileSystemModule = 'node:fs';
const { readFileSync } = (await import(fileSystemModule)) as {
  readFileSync: (path: string, encoding: string) => string;
};

test('the installers embed the WebView2 offline installer', () => {
  const config = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
  expect(config.bundle.windows.webviewInstallMode.type).toBe('offlineInstaller');
});

export {};
