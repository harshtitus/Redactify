@echo off
REM Redactify CLI shim for the test-suite adapter.
REM
REM tests/conftest.py invokes the engine as a subprocess when
REM REDACTIFY_ENGINE=cli, passing:
REM
REM     <binary> <operation> --input <path> --job <job.json>
REM
REM This shim forwards every argument to `python -m redactify`, so the CLI
REM backend exercises the same code path as the library backend.
REM
REM Usage:
REM     set REDACTIFY_ENGINE=cli
REM     set REDACTIFY_BIN=%CD%\tools\redactify_cli.cmd

setlocal
set "REPO_ROOT=%~dp0.."
REM Force UTF-8 for stdin/stdout/stderr. The redacted output contains the block
REM character by default, and a console using a legacy codepage cannot encode
REM it, which would make the CLI emit no JSON at all.
set "PYTHONIOENCODING=utf-8"
set "PYTHONUTF8=1"
"%REPO_ROOT%\.venv\Scripts\python.exe" -m redactify %*
exit /b %ERRORLEVEL%
