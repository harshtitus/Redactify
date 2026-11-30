"""Run the Rust pipeline against a real PDF, to confirm the GUI path works.

The GUI uses the Rust engine, not the Python one, so a fix proven in Python
does not prove the application is fixed. This drives the same `run_pipeline`
entry point the `apply_redactions` command calls.

One-off diagnostic, not part of the test suite.

Usage::

    .\\.venv\\Scripts\\python.exe tools/check_rust_pipeline.py test.pdf guidelines
"""

from __future__ import annotations

import shutil
import subprocess
import sys
import textwrap
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent


def main(argv: list[str]) -> int:
    if len(argv) < 3:
        print(__doc__)
        return 2

    source = Path(argv[1]).resolve()
    word = argv[2]

    # A test that lives in the crate so it can call the private pipeline.
    harness = REPO_ROOT / "src-tauri" / "tests" / "real_pdf_check.rs"
    harness.parent.mkdir(parents=True, exist_ok=True)

    harness.write_text(
        textwrap.dedent(
            f'''
            //! Temporary harness: redact a real PDF through the Rust pipeline.

            use redactify_lib::engine::pipeline::{{
                run_pipeline, CancelToken, PipelineOptions,
            }};
            use redactify_lib::engine::replacement::ReplacementMode;
            use redactify_lib::models::{{MatchType, RedactionRule, RuleCategory}};

            #[test]
            fn real_pdf() {{
                let source = std::path::PathBuf::from(r"{source}");
                let output = std::path::PathBuf::from(r"{source}.rust.pdf");

                let rule = RedactionRule {{
                    id: "rule-1".to_string(),
                    name: "{word}".to_string(),
                    pattern: "{word}".to_string(),
                    match_type: MatchType::Literal,
                    case_sensitive: false,
                    whole_word: true,
                    enabled: true,
                    replacement: None,
                    category: RuleCategory::Custom,
                    priority: 0,
                    confidence: None,
                    label: None,
                }};

                let options = PipelineOptions {{
                    replacement_mode: ReplacementMode::Fixed {{ value: "[GONE]".to_string() }},
                    ..Default::default()
                }};

                let outcome = run_pipeline(
                    &source,
                    &output,
                    &[rule],
                    &options,
                    &CancelToken::new(),
                )
                .expect("pipeline should succeed");

                println!("REPLACEMENTS={{}}", outcome.replacement_count);
                println!("OUTPUT={{}}", output.display());
            }}
            '''
        ).strip()
        + "\n",
        encoding="utf-8",
    )

    try:
        result = subprocess.run(
            ["cargo", "test", "--test", "real_pdf_check", "--", "--nocapture"],
            cwd=REPO_ROOT / "src-tauri",
            capture_output=True,
            text=True,
        )
        for line in result.stdout.splitlines():
            if "REPLACEMENTS=" in line or "OUTPUT=" in line or "test result" in line:
                print(line.strip())
        if result.returncode != 0:
            print(result.stderr[-3000:])
            return 1
    finally:
        harness.unlink(missing_ok=True)

    produced = Path(f"{source}.rust.pdf")
    if not produced.exists():
        print("no output produced")
        return 1

    from pypdf import PdfReader

    before = PdfReader(str(source))
    after = PdfReader(str(produced))
    total_before = sum(
        (p.extract_text() or "").lower().count(word.lower()) for p in before.pages
    )
    total_after = sum(
        (p.extract_text() or "").lower().count(word.lower()) for p in after.pages
    )

    print(f"'{word}' before: {total_before} | after: {total_after}")

    corrupt = 0
    for index in range(len(before.pages)):
        old = (before.pages[index].extract_text() or "").strip()
        new = (after.pages[index].extract_text() or "").strip()
        if word.lower() not in old.lower() and old != new:
            print(f"  page {index + 1}: CHANGED but had no '{word}'")
            corrupt += 1

    if total_after:
        print(f"FAIL: {total_after} occurrence(s) survived")
        return 1
    if corrupt:
        print(f"FAIL: {corrupt} unrelated page(s) changed")
        return 1

    print("PASS: Rust pipeline removed every occurrence, untouched pages intact")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
