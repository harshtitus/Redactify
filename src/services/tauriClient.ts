/**
 * Typed IPC wrapper over the Tauri command layer.
 *
 * This is the only module in the frontend that invokes a Tauri command. Every
 * call is typed against the Rust signature, and every failure is normalised to
 * an `AppError` so callers never have to inspect an unknown thrown value.
 *
 * The frontend deliberately performs none of the work itself (TRD section 6.1):
 * no encryption, no key derivation, no recovery-file generation, no direct
 * filesystem access, no redaction. It calls a command and renders the result.
 */

import { invoke } from "@tauri-apps/api/core";

import type { AppError } from "../types/common";

/** The backend returned a structured error. */
export class IpcError extends Error {
  readonly code: string;
  readonly diagnostic: string | undefined;

  constructor(code: string, message: string, diagnostic?: string) {
    super(message);
    this.name = "IpcError";
    this.code = code;
    this.diagnostic = diagnostic;
  }

  toAppError(): AppError {
    return this.diagnostic === undefined
      ? { code: this.code, message: this.message }
      : { code: this.code, message: this.message, diagnostic: this.diagnostic };
  }
}

/** The frontend is running outside Tauri, so no command can be reached. */
export class BridgeUnavailableError extends Error {
  constructor() {
    super(
      "The Redactify backend is not reachable. Run the desktop application " +
        "rather than the browser dev server.",
    );
    this.name = "BridgeUnavailableError";
  }
}

function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Normalise anything the backend throws into an `IpcError`. */
function toIpcError(raw: unknown): IpcError {
  if (raw && typeof raw === "object" && "code" in raw && "message" in raw) {
    const payload = raw as { code: unknown; message: unknown; diagnostic?: unknown };
    const diagnostic = typeof payload.diagnostic === "string" ? payload.diagnostic : undefined;
    return new IpcError(String(payload.code), String(payload.message), diagnostic);
  }
  if (raw instanceof Error) {
    return new IpcError("IPC_ERROR", raw.message);
  }
  return new IpcError("IPC_ERROR", String(raw));
}

/**
 * Invoke a Tauri command.
 *
 * `args` keys must match the Rust parameter names exactly: Tauri deserialises
 * by name, and a mismatch surfaces as a confusing "missing required key" error
 * from the macro-generated handler rather than a type error here.
 */
export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) {
    throw new BridgeUnavailableError();
  }
  try {
    return await invoke<T>(command, args);
  } catch (raw) {
    throw toIpcError(raw);
  }
}

/** True when the frontend is running inside the Tauri shell. */
export const bridgeAvailable = isTauri;
