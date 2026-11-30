"""Command-line interface.

``tests/conftest.py`` drives the application through this CLI when
``REDACTIFY_ENGINE=cli`` (the default). The contract is fixed by
``_run_cli`` in the conftest:

    <binary> detect  --input <path> --job <job.json>
    <binary> redact  --input <path> --job <job.json>
    <binary> recover --input <path> --job <job.json>

The job file is JSON. For ``redact`` the job contains ``output``,
``create_recovery`` and ``password``. For ``recover`` it contains ``recovery``,
``password`` and ``output``.

Output rules
------------
* stdout carries exactly one JSON object and nothing else, so the caller can
  ``json.loads`` it.
* A non-zero exit code means the invocation itself failed. A document-level
  failure is reported as ``{"success": false, "error": ...}`` with exit code 0,
  because the caller distinguishes the two.
* Nothing sensitive is printed: no matched values, no passwords.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any, Dict, List, Optional

from . import __version__
from .engine import JobContext, analyse, detect, load_presets, redact, recover
from .errors import RedactifyError


def _load_job(path: Optional[str]) -> Dict[str, Any]:
    """Read the JSON job specification.

    The file is read as ``utf-8-sig``, which strips a leading byte-order mark if
    one is present and behaves identically to ``utf-8`` when it is not. Windows
    text editors and ``Set-Content -Encoding utf8`` add a BOM by default, and a
    job file that cannot be read because of one is a needless failure.
    """
    if not path:
        return {}
    try:
        return json.loads(Path(path).read_text(encoding="utf-8-sig"))
    except OSError as exc:
        raise RedactifyError(f"The job file could not be read: {exc}") from exc
    except UnicodeDecodeError as exc:
        raise RedactifyError(
            "The job file is not valid UTF-8 text."
        ) from exc
    except json.JSONDecodeError as exc:
        raise RedactifyError(f"The job file is not valid JSON: {exc.msg}") from exc


def _emit(payload: Any) -> None:
    """Write exactly one JSON object to stdout.

    The stream is reconfigured to UTF-8 first. Without this, a replacement
    containing a non-ASCII character (the default block character, for example)
    raises ``UnicodeEncodeError`` on a console using a legacy codepage, and the
    caller receives no JSON at all. The payload itself is still written with
    ``ensure_ascii=False`` so the output is readable, but the encoding is
    pinned so it cannot depend on the machine's locale.
    """
    try:
        sys.stdout.reconfigure(encoding="utf-8", errors="strict")  # type: ignore[union-attr]
    except (AttributeError, ValueError):  # pragma: no cover - stream not reconfigurable
        pass

    json.dump(payload, sys.stdout, ensure_ascii=False)
    sys.stdout.write("\n")
    sys.stdout.flush()


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="redactify",
        description="Offline document redaction and sanitisation.",
    )
    parser.add_argument("--version", action="version", version=f"redactify {__version__}")
    subparsers = parser.add_subparsers(dest="operation")

    for operation in ("detect", "redact", "recover", "analyse"):
        sub = subparsers.add_parser(operation)
        sub.add_argument("--input", required=True, help="Input document path")
        sub.add_argument("--job", help="Path to a JSON job specification")
        if operation in ("redact", "recover"):
            sub.add_argument("--output", help="Output document path")
        if operation == "recover":
            sub.add_argument("--recovery", help="Recovery container path")
            sub.add_argument("--password", help="Recovery password")

    presets_parser = subparsers.add_parser("presets")
    presets_parser.add_argument("--json", action="store_true")

    return parser


def main(argv: Optional[List[str]] = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(argv)

    if args.operation is None:
        parser.print_help(sys.stderr)
        return 2

    if args.operation == "presets":
        _emit(load_presets())
        return 0

    try:
        job = _load_job(args.job)
    except RedactifyError as exc:
        _emit({"success": False, "error": str(exc), "error_code": exc.code})
        return 0

    context = JobContext(job_id=job.get("job_id", ""))

    try:
        if args.operation == "detect":
            detections = detect(args.input, job, context)
            _emit({"success": True, "detections": detections, "count": len(detections)})
            return 0

        if args.operation == "analyse":
            _emit({"success": True, **analyse(args.input, job)})
            return 0

        if args.operation == "redact":
            output = args.output or job.get("output")
            if not output:
                _emit(
                    {
                        "success": False,
                        "error": "A redact operation requires an output path.",
                        "error_code": "INVALID_REQUEST",
                    }
                )
                return 0
            _emit(redact(args.input, output, job, context))
            return 0

        if args.operation == "recover":
            output = args.output or job.get("output")
            container = args.recovery or job.get("recovery")
            password = args.password if args.password is not None else job.get("password")
            if not output or not container or password is None:
                _emit(
                    {
                        "success": False,
                        "error": (
                            "A recover operation requires --recovery, --password "
                            "and --output."
                        ),
                        "error_code": "INVALID_REQUEST",
                    }
                )
                return 0
            _emit(recover(args.input, container, password, output, context))
            return 0

    except RedactifyError as exc:
        # Rule/regex errors and cancellation are reported, not raised, so the
        # caller always receives a JSON object.
        _emit({"success": False, "error": str(exc), "error_code": exc.code})
        return 0
    except Exception as exc:  # noqa: BLE001 - never leak a traceback to stdout
        _emit(
            {
                "success": False,
                "error": f"Internal error: {type(exc).__name__}",
                "error_code": "INTERNAL_ERROR",
            }
        )
        return 1

    parser.print_help(sys.stderr)
    return 2


if __name__ == "__main__":  # pragma: no cover
    raise SystemExit(main())
