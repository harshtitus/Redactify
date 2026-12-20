---
title: "Specifications"
description: "A map of Redactify's technical requirements document by topic, with the test specification and the decision log."
---

# Specifications

The [technical requirements document (TRD 1.4)](https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md)
is the specification of record. Where any other document, this site included,
disagrees with it, the TRD wins. This page shows where to look.

## Start with

| Topic | TRD sections |
|---|---|
| Purpose and stack | [1 Purpose][TRD-1], [2 Technology stack][TRD-2] |
| Architecture and layout | [3 Architecture][TRD-3], [4 Principles][TRD-4], [5 Project structure][TRD-5] |
| Done means | [74 Acceptance criteria][TRD-74], [76 Constraints][TRD-76], [77 Definition of done][TRD-77] |
| Deferred work and history | [72 Deferrals and history][TRD-72] |

## By topic

| Topic | TRD sections |
|---|---|
| Interface | [6 Frontend][TRD-6], [7 State model][TRD-7] |
| Commands (IPC) | [8 Command interface][TRD-8], [9 Requests and responses][TRD-9], [10 Tauri IPC][TRD-10] |
| Rules and matching | [13 Rule model][TRD-13] to [19 Regular expression security][TRD-19] |
| The redaction job | [20 Pipeline][TRD-20] to [23 Job requirements][TRD-23] |
| File formats | [24 Supported formats][TRD-24] to [37 Adapter requirements][TRD-37] |
| OCR and images | [34 OCR][TRD-34], [35 OCR confidence][TRD-35], [36 Image redaction][TRD-36] |
| Replacement and tags | [38 Redaction modes][TRD-38], [40 Placeholder management][TRD-40] |
| Recovery and restore | [43 Recovery architecture][TRD-43] to [48 Recovery container extension][TRD-48] |
| Cryptography | [49 Encryption][TRD-49] to [53 Secure memory][TRD-53] |
| Settings and presets | [55 Configuration storage][TRD-55] to [60 Financial presets][TRD-60] |
| Errors, logging, files | [61 File validation][TRD-61], [65 Temporary files][TRD-65] to [68 Error handling][TRD-68] |
| Verification | [69 Output verification][TRD-69] to [71 Verification requirements][TRD-71] |
| Drawn boxes | [80 Manual region redaction][TRD-80] |
| Python engine | [73 The Python engine][TRD-73] |
| Tests | [62 Testing requirements][TRD-62] |

## Other documents

- [Test suite specification](https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TEST_SUITE_GENERATION_SPEC_1_2.md):
  how tests are designed, traced to requirements and gated.
- [Decision log](https://github.com/harshtitus/Redactify/blob/main/docs/IMPLEMENTATION_DECISIONS.md):
  the owner's decisions where the TRD leaves a choice open.
- [Status](https://github.com/harshtitus/Redactify/blob/main/docs/STATUS.md):
  what is implemented today.

[TRD-1]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#1-purpose
[TRD-2]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#2-technology-stack
[TRD-3]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#3-technical-architecture
[TRD-4]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#4-architectural-principles
[TRD-5]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#5-project-structure
[TRD-6]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#6-frontend-technical-requirements
[TRD-7]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#7-frontend-state-model
[TRD-8]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#8-backend-command-interface
[TRD-9]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#9-ipc-request-and-response-requirements
[TRD-10]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#10-tauri-ipc-requirements
[TRD-13]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#13-redaction-rule-model
[TRD-19]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#19-regular-expression-security
[TRD-20]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#20-redaction-pipeline
[TRD-23]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#23-processing-job-requirements
[TRD-24]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#24-supported-document-formats
[TRD-34]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#34-ocr-processing
[TRD-35]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#35-ocr-confidence
[TRD-36]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#36-image-redaction
[TRD-37]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#37-document-adapter-requirements
[TRD-38]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#38-redaction-modes
[TRD-40]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#40-placeholder-management
[TRD-43]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#43-recovery-architecture
[TRD-48]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#48-recovery-container-extension
[TRD-49]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#49-encryption-requirements
[TRD-53]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#53-secure-memory-handling
[TRD-55]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#55-configuration-storage
[TRD-60]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#60-financial-presets
[TRD-61]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#61-file-validation
[TRD-62]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#62-testing-requirements
[TRD-65]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#65-temporary-files
[TRD-68]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#68-error-handling
[TRD-69]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#69-output-verification
[TRD-71]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#71-verification-requirements
[TRD-72]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#72-deferrals-and-history
[TRD-73]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#73-the-python-engine
[TRD-74]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#74-acceptance-criteria--technical-implementation
[TRD-76]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#76-technical-constraints
[TRD-77]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#77-definition-of-done
[TRD-80]: https://github.com/harshtitus/Redactify/blob/main/docs/REDACTIFY_TRD_1_4.md#80-manual-region-redaction
