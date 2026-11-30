// src/types/appVersion.test.ts
/**
 * Requirement: P7 (2026-11-29): the version shown in the header is the build's
 * version, not a hand-written constant (it said v0.1.0 on a 1.0.0 build).
 * Technique: requirements_based_testing
 * Oracle: Independent - reads the three manifests from disk and compares them
 *         with the constant the header renders
 */

import { APP_VERSION } from './common';

// Read the manifests from disk, not through the module graph (same approach as
// RedactionPanel.contrast.test.tsx), so the oracle is independent of the import.
const fileSystemModule = 'node:fs';
const { readFileSync } = (await import(fileSystemModule)) as {
  readFileSync: (path: string, encoding: string) => string;
};

describe('the version shown is the build version', () => {
  test('APP_VERSION equals package.json, tauri.conf.json and Cargo.toml', () => {
    const packageVersion = JSON.parse(readFileSync('package.json', 'utf8')).version;
    const tauriVersion = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8')).version;
    const cargoVersion = /^version\s*=\s*"([^"]+)"/m.exec(
      readFileSync('src-tauri/Cargo.toml', 'utf8'),
    )?.[1];

    expect(APP_VERSION).toBe(packageVersion);
    expect(tauriVersion).toBe(packageVersion);
    expect(cargoVersion).toBe(packageVersion);
    expect(APP_VERSION).not.toBe('0.1.0');
  });
});
