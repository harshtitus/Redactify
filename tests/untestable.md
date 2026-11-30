# Untestable Requirements

This document tracks requirements from REDACTIFY_TEST_REQUIREMENTS.md that cannot be tested with available environment, require manual review, or need source code inspection.

## ASSESSMENT_ONLY Requirements

These requirements require source code inspection, dependency analysis, or manual review rather than automated testing.

### CRY-001: AES-256-GCM Source Inspection
- **Status**: ASSESSMENT_ONLY
- **Reason**: "The AI agent SHALL inspect the source code rather than relying solely on configuration strings"
- **Verification**: Requires manual source code review to confirm AES-256-GCM usage
- **Environment Limitation**: Cannot verify implementation without access to actual source code

### CRY-007: Key Storage - Source Inspection
- **Status**: ASSESSMENT_ONLY
- **Reason**: "Inspect source code and runtime behaviour. Verify encryption keys are not: Hard-coded, Logged, Stored in plaintext, Included in source control, Stored beside recovery data"
- **Verification**: Requires source code search and runtime memory analysis
- **Environment Limitation**: Cannot inspect actual implementation source or runtime memory

### CRY-008: Password Storage - Source Inspection
- **Status**: ASSESSMENT_ONLY
- **Reason**: "Verify passwords are never: Logged, Written to configuration, Included in error messages, Included in telemetry, Stored as plaintext"
- **Verification**: Requires source code search and configuration review
- **Environment Limitation**: Cannot inspect actual implementation source

### CRY-011/CRY-012: Cryptographic Library Assessment
- **Status**: ASSESSMENT_ONLY
- **Reason**: "The agent SHALL determine: [library details]. Report the answers. Do not recommend custom cryptographic implementations where established libraries are available."
- **Verification**: Requires dependency analysis and library version checking
- **Environment Limitation**: Cannot inspect actual dependencies

### CRY-013: Randomness Assessment
- **Status**: ASSESSMENT_ONLY
- **Reason**: "Verify cryptographic randomness comes from an appropriate operating-system-backed CSPRNG. Do not use Math.random() for cryptographic key/nonce generation."
- **Verification**: Requires source code inspection of random number generation
- **Environment Limitation**: Cannot inspect actual implementation

### CRY-014: Secure Deletion Assessment
- **Status**: ASSESSMENT_ONLY
- **Reason**: "The agent SHALL inspect how temporary sensitive files are deleted. Normal filesystem deletion does NOT necessarily guarantee physical secure erasure from storage media."
- **Verification**: Requires source code inspection and OS-level analysis
- **Environment Limitation**: Cannot inspect actual implementation or verify physical erasure

### CRY-015: Memory Exposure Assessment
- **Status**: ASSESSMENT_ONLY
- **Reason**: "Inspect whether sensitive plaintext is: Copied unnecessarily, Stored globally, Retained after processing, Included in debug structures, Sent to the frontend unnecessarily"
- **Verification**: Requires source code inspection and runtime memory analysis
- **Environment Limitation**: Cannot inspect actual implementation or runtime memory

### CRY-016: Frontend Data Exposure
- **Status**: ASSESSMENT_ONLY
- **Reason**: "Inspect the IPC responses. Determine whether the frontend receives sensitive data when it does not need them."
- **Verification**: Requires IPC message inspection and frontend code review
- **Environment Limitation**: Cannot inspect actual IPC implementation or frontend

### CRY-017: Browser DevTools Assessment
- **Status**: ASSESSMENT_ONLY
- **Reason**: "If development tooling can expose sensitive document content, ensure production builds do not unnecessarily expose: Debug state, Full document contents, Encryption keys, Recovery mappings, Sensitive IPC payloads"
- **Verification**: Requires build configuration review and DevTools inspection
- **Environment Limitation**: Cannot inspect actual build or DevTools exposure

### RUST-001: Rust-Specific Tests
- **Status**: ASSESSMENT_ONLY
- **Reason**: "The agent SHOULD use Rust-native testing infrastructure. The agent SHOULD use cargo test and relevant tooling where available."
- **Verification**: Requires Rust toolchain and actual Rust source
- **Environment Limitation**: No Rust source available in test environment

### RUST-002: Rust Static Analysis
- **Status**: ASSESSMENT_ONLY
- **Reason**: "Run cargo clippy --all-targets --all-features -- -D warnings where available. Additional tools may be used if already configured."
- **Verification**: Requires Rust toolchain and actual source
- **Environment Limitation**: No Rust toolchain in test environment

### RUST-003: Rust `unsafe` Blocks
- **Status**: ASSESSMENT_ONLY
- **Reason**: "Every use of `unsafe` shall be reviewed. The report should state: [details]"
- **Verification**: Requires source code search for `unsafe` blocks
- **Environment Limitation**: No Rust source available

### RUST-004: Panic Handling
- **Status**: ASSESSMENT_ONLY
- **Reason**: "The agent should inspect whether untrusted document input can trigger panic."
- **Verification**: Requires source code inspection
- **Environment Limitation**: No Rust source available

### RUST-005: Memory Safety
- **Status**: ASSESSMENT_ONLY
- **Reason**: "Because Rust is used, memory safety should generally be stronger. However, the agent must still inspect: Unsafe blocks, Native dependencies, FFI, OCR engines, Image libraries, PDF libraries"
- **Verification**: Requires source code inspection and dependency analysis
- **Environment Limitation**: No source available

### RUST-006: FFI Security
- **Status**: ASSESSMENT_ONLY
- **Reason**: "If Rust calls C/C++ libraries: Inspect [boundaries]. Report unsafe boundaries."
- **Verification**: Requires source code inspection of FFI boundaries
- **Environment Limitation**: No source available

### RUST-007: Archive Security
- **Status**: ASSESSMENT_ONLY
- **Reason**: "DOCX/XLSX/PPTX processing involves ZIP archives. Test: [zip slip, etc.]"
- **Verification**: Requires source code inspection of archive handling
- **Environment Limitation**: No source available

### RUST-008: Hard-Coded Secret Detection
- **Status**: ASSESSMENT_ONLY
- **Reason**: "Search the source code for [patterns]. Determine whether any real credentials or cryptographic secrets are hard-coded."
- **Verification**: Requires source code search
- **Environment Limitation**: No source available

### RUST-009: Source-Code Security Patterns
- **Status**: ASSESSMENT_ONLY
- **Reason**: "Search for dangerous constructs such as [patterns]. Each occurrence must be assessed in context."
- **Verification**: Requires source code search
- **Environment Limitation**: No source available

### SUPPLY-001: Supply Chain Assessment
- **Status**: ASSESSMENT_ONLY
- **Reason**: "The agent should assess: [supply chain]. Report: [details]"
- **Verification**: Requires dependency tree analysis and vulnerability scanning
- **Environment Limitation**: No actual project dependencies to analyze

### ISM-001: ISM Security Assessment
- **Status**: ASSESSMENT_ONLY
- **Reason**: "The agent should assess the source against applicable Australian Signals Directorate Information Security Manual principles."
- **Verification**: Requires comprehensive source code and architecture review
- **Environment Limitation**: No source available

### OWASP-001: OWASP Assessment
- **Status**: ASSESSMENT_ONLY
- **Reason**: "Where relevant, assess: [OWASP categories]. For desktop applications, adapt the assessment to the actual attack surface."
- **Verification**: Requires comprehensive security review
- **Environment Limitation**: No source available

### SEC-CLAIM: Security Claim Assessment
- **Status**: ASSESSMENT_ONLY
- **Reason**: "The AI agent SHALL search the source code for claims such as: [claims]. The agent should verify that the implementation actually supports the claim."
- **Verification**: Requires source code search
- **Environment Limitation**: No source available

---

## NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT

These requirements require environment capabilities not available in the test harness.

### PDF-003/004: Copy/Paste and Search Tests
- **Status**: NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT
- **Reason**: Requires actual PDF viewer/editor to test copy/paste and search functionality
- **Environment Limitation**: Test environment has pypdf for extraction but no GUI PDF viewer

### PDF-005: Black Rectangle Vulnerability (Full Verification)
- **Status**: PARTIALLY_TESTABLE
- **Reason**: Tests use pypdf extraction which may not catch all overlay techniques (e.g., vector graphics, form XObjects)
- **Environment Limitation**: Cannot fully verify all PDF redaction bypass techniques without comprehensive PDF analysis

### PDF-009/010: Hidden PDF Content / Embedded Files
- **Status**: PARTIALLY_TESTABLE
- **Reason**: pypdf may not expose all hidden content types (off-page, invisible text, embedded files with specific encoding)
- **Environment Limitation**: pypdf capabilities may not cover all edge cases

### OCR-001/002/003/004: OCR Tests
- **Status**: NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT
- **Reason**: Requires tesseract OCR engine installed and configured
- **Environment Limitation**: tesseract not installed in test environment

### IMAGE-001/002: Image Redaction Tests
- **Status**: PARTIALLY_TESTABLE
- **Reason**: Requires PIL/Pillow for image manipulation and potentially tesseract for OCR verification
- **Environment Limitation**: PIL available but tesseract not available

### DOCX-001: XML Residual Search
- **Status**: TESTABLE
- **Reason**: Uses python-docx and zipfile - both available
- **Note**: This IS testable with current environment

### XLSX-001: Hidden Sheet
- **Status**: TESTABLE
- **Reason**: Uses openpyxl - available
- **Note**: This IS testable with current environment

### PPTX-001: Speaker Notes
- **Status**: TESTABLE
- **Reason**: Uses python-pptx - available
- **Note**: This IS testable with current environment

### NET-001: Network Runtime Test
- **Status**: PARTIALLY_TESTABLE
- **Reason**: Can disable network and test workflow, but cannot verify no background network calls without system-level monitoring
- **Environment Limitation**: No system-level network monitoring

### TAURI-IPC: IPC Security Tests
- **Status**: NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT
- **Reason**: Requires actual Tauri application with IPC interface
- **Environment Limitation**: No Tauri application running

### TAURI-CAPABILITY: Capability Assessment
- **Status**: NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT
- **Reason**: Requires actual Tauri configuration file (tauri.conf.json) to inspect
- **Environment Limitation**: No Tauri configuration available

### FRONTEND-UI: Frontend Tests (UI-001 through UI-008)
- **Status**: NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT
- **Reason**: Requires React frontend running in browser with test automation (Playwright/Selenium)
- **Environment Limitation**: No frontend application running

### LARGE-001: Large Document Tests
- **Status**: PARTIALLY_TESTABLE
- **Reason**: Can test large text files but not large PDFs/Office docs without generators
- **Environment Limitation**: Limited test file generators

### POLYGLOT-001: Document Polyglot Tests
- **Status**: NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT
- **Reason**: Requires creation of polyglot files (files valid as multiple formats)
- **Environment Limitation**: Complex to generate programmatically

### FUZZ-001: Fuzz Testing
- **Status**: NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT
- **Reason**: Requires fuzzing infrastructure (AFL, libFuzzer, etc.) and long-running tests
- **Environment Limitation**: No fuzzing infrastructure

### MUTATION-001: Mutation Testing
- **Status**: NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT
- **Reason**: Requires mutation testing tool (mutmut, etc.) and significant compute time
- **Environment Limitation**: No mutation testing infrastructure

### CI-001: CI Requirements
- **Status**: NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT
- **Reason**: Requires actual CI/CD pipeline configuration
- **Environment Limitation**: No CI/CD pipeline in test environment

### RELEASE-001: Release Gate
- **Status**: NOT_TESTABLE_WITH_AVAILABLE_ENVIRONMENT
- **Reason**: Requires actual release process and production deployment
- **Environment Limitation**: No release process in test environment

---

## NOT_APPLICABLE

These requirements don't apply to the current test suite implementation.

### RED-012+: Additional Custom Keyword Tests
- **Status**: NOT_APPLICABLE
- **Reason**: Requirements only specify RED-001 through RED-011

### RED-REGEX-004+: Additional Regex Tests
- **Status**: NOT_APPLICABLE
- **Reason**: Requirements only specify RED-REGEX-001 through RED-REGEX-003

### PDF-011+: Additional PDF Tests
- **Status**: NOT_APPLICABLE
- **Reason**: Requirements only specify PDF-001 through PDF-010

### REC-008+: Additional Recovery Tests
- **Status**: NOT_APPLICABLE
- **Reason**: Requirements only specify REC-001 through REC-007

### CRY-009+: Additional Crypto Tests
- **Status**: NOT_APPLICABLE
- **Reason**: Requirements only specify CRY-001 through CRY-008

### UI-009+: Additional Frontend Tests
- **Status**: NOT_APPLICABLE
- **Reason**: Requirements only specify UI-001 through UI-008