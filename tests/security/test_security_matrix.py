

"""
Security Test Matrix — Maps tests to ASVS 5.0.0 and TCASVS verification areas.

This file provides a mapping from each security test to its corresponding
ASVS 5.0.0 chapter/section and TCASVS chapter/verification area.
Used for traceability and coverage reporting.
"""

from __future__ import annotations

import ast
from pathlib import Path

import pytest

# Technique: requirements_based_testing
# Oracle: Independent - verifies output via independent text comparison

# =============================================================================
# ASVS 5.0.0 Verification Areas Mapping
# =============================================================================

ASVS_MAPPING = {
    # V4: Encoding & Sanitisation
    "V4.1": {
        "description": "Verify that all input validation controls are implemented on the server side.",
        "tests": [
            "test_rs_001_invalid_pattern_rejected",
            "test_rs_002_oversized_pattern_rejected",
            "test_rs_003_redos_candidate_handled",
            "test_rs_004_unknown_fields_rejected",
            "test_rs_005_wrong_types_rejected",
            "test_rs_006_empty_pattern_rejected",
        ],
    },
    "V4.2": {
        "description": "Verify that output encoding is context-appropriate.",
        "tests": [
            "test_wp_002_script_execution_prevention",
            "test_wp_001_csp_header_present",
        ],
    },
    "V4.3": {
        "description": "Verify that input validation is performed on all parameters.",
        "tests": [
            "test_fe_001_extension_signature_mismatch_rejected",
            "test_fe_002_polyglot_document_rejected",
            "test_fe_003_truncated_malformed_document_handled",
            "test_fe_004_zip_bomb_in_import_rejected",
            "test_fe_005_windows_reserved_names_import",
            "test_fe_006_path_traversal_in_import_rejected",
            "test_fe_007_truncated_zips_rejected",
        ],
    },

    # V5: Validation & Business Logic
    "V5.1": {
        "description": "Verify that all business logic flows are validated.",
        "tests": [
            "test_rc_001_wrong_password_rejected",
            "test_rc_002_tampered_ciphertext_rejected",
            "test_rc_003_unbounded_kdf_params_rejected",
            "test_rc_004_auth_before_parsing_rejected",
            "test_rc_005_nonce_salt_uniqueness_enforced",
            "test_rc_006_replay_attack_rejected",
            "test_rc_007_cross_document_recovery_rejected",
        ],
    },
    "V5.2": {
        "description": "Verify that business logic validation is implemented.",
        "tests": [
            "test_fs_001_original_file_protection_unchanged",
            "test_fs_002_path_traversal_rejected",
            "test_fs_003_windows_reserved_names_rejected",
            "test_fs_004_zip_bomb_rejected",
            "test_fs_004_valid_docx_with_oversize_member_rejected",
            "test_fs_005_symlink_rejected",
            "test_fs_006_path_separator_injection_rejected",
        ],
    },
    "V5.3": {
        "description": "Verify that the application fails securely.",
        "tests": [
            "test_lt_001_no_secrets_in_logs",
            "test_lt_002_no_secrets_in_temp_files",
            "test_lt_003_error_messages_no_secrets",
            "test_lt_004_temp_file_cleanup",
        ],
    },

    # V7: Cryptography
    "V7.1": {
        "description": "Verify that cryptographic modules use approved algorithms.",
        "tests": [
            "test_rc_001_wrong_password_rejected",
            "test_rc_002_tampered_ciphertext_rejected",
        ],
    },
    "V7.2": {
        "description": "Verify that cryptographic keys are properly managed.",
        "tests": [
            "test_rc_003_unbounded_kdf_params_rejected",
            "test_rc_005_nonce_salt_uniqueness_enforced",
        ],
    },
    "V7.3": {
        "description": "Verify that cryptographic operations use secure parameters.",
        "tests": [
            "test_rc_004_auth_before_parsing_rejected",
            "test_rc_006_replay_attack_rejected",
        ],
    },
    "V7.4": {
        "description": "Verify that random values are generated using a CSPRNG.",
        "tests": [
            "test_rc_005_nonce_salt_uniqueness_enforced",
            "test_rc_007_cross_document_recovery_rejected",
        ],
    },

    # V9: Data Protection
    "V9.1": {
        "description": "Verify that sensitive data is protected in logs.",
        "tests": [
            "test_lt_001_no_secrets_in_logs",
            "test_lt_003_error_messages_no_secrets",
        ],
    },
    "V9.2": {
        "description": "Verify that sensitive data is protected in temporary files.",
        "tests": [
            "test_lt_002_no_secrets_in_temp_files",
            "test_lt_004_temp_file_cleanup",
        ],
    },
    "V9.3": {
        "description": "Verify that sensitive data is protected in memory.",
        "tests": [
            "test_lt_002_no_secrets_in_temp_files",
            "test_lt_004_temp_file_cleanup",
        ],
    },

    # V11: Communications
    "V11.1": {
        "description": "Verify that all communications are encrypted.",
        "tests": [
            "test_bc_004_no_outbound_connections",
            "test_nb_001_no_outbound_during_processing",
            "test_nb_003_no_network_in_import",
        ],
    },
    "V11.2": {
        "description": "Verify that the application works offline.",
        "tests": [
            "test_nb_002_offline_bundle_check",
        ],
    },

    # V12: File Handling
    "V12.1": {
        "description": "Verify that file uploads are validated.",
        "tests": [
            "test_fe_001_extension_signature_mismatch_rejected",
            "test_fe_002_polyglot_document_rejected",
            "test_fe_003_truncated_malformed_document_handled",
        ],
    },
    "V12.2": {
        "description": "Verify that file paths are validated.",
        "tests": [
            "test_fs_002_path_traversal_rejected",
            "test_fs_003_windows_reserved_names_rejected",
            "test_fs_005_symlink_rejected",
            "test_fs_006_path_separator_injection_rejected",
            "test_fe_005_windows_reserved_names_import",
            "test_fe_006_path_traversal_in_import_rejected",
        ],
    },
    "V12.3": {
        "description": "Verify that file processing is secure.",
        "tests": [
            "test_fs_004_zip_bomb_rejected",
            "test_fs_004_valid_docx_with_oversize_member_rejected",
            "test_fe_004_zip_bomb_in_import_rejected",
            "test_fe_007_truncated_zips_rejected",
        ],
    },

    # V13: Configuration
    "V13.1": {
        "description": "Verify that the application is configured securely.",
        "tests": [
            "test_bc_001_least_privilege_tauri_capabilities",
            "test_bc_002_devtools_shell_absence",
            "test_bc_003_forbidden_patterns_not_in_code",
        ],
    },
    "V13.2": {
        "description": "Verify that the build process is secure.",
        "tests": [
            "test_bc_004_no_outbound_connections",
        ],
    },

    # V14: Web Frontend Security
    "V14.1": {
        "description": "Verify that CSP is implemented.",
        "tests": [
            "test_wp_001_csp_header_present",
        ],
    },
    "V14.2": {
        "description": "Verify that script execution is prevented.",
        "tests": [
            "test_wp_002_script_execution_prevention",
        ],
    },
    "V14.3": {
        "description": "Verify that capability sets are restricted.",
        "tests": [
            "test_wp_003_capability_set_restricted",
        ],
    },
}

# =============================================================================
# TCASVS Verification Areas Mapping
# =============================================================================

TCASVS_MAPPING = {
    # Chapter 1: Architecture
    "1.1": {
        "description": "Threat model documented and maintained.",
        "tests": [
            "test_bc_001_least_privilege_tauri_capabilities",
            "test_bc_002_devtools_shell_absence",
        ],
    },
    "1.2": {
        "description": "Attack surface minimized.",
        "tests": [
            "test_bc_003_forbidden_patterns_not_in_code",
            "test_bc_004_no_outbound_connections",
        ],
    },
    "1.3": {
        "description": "Trust boundaries defined and enforced.",
        "tests": [
            "test_fs_002_path_traversal_rejected",
            "test_fs_006_path_separator_injection_rejected",
            "test_fe_006_path_traversal_in_import_rejected",
        ],
    },

    # Chapter 2: Build & Environment
    "2.1": {
        "description": "Release build hardening applied.",
        "tests": [
            "test_bc_002_devtools_shell_absence",
        ],
    },
    "2.2": {
        "description": "No debug symbols in production.",
        "tests": [
            "test_bc_002_devtools_shell_absence",
        ],
    },
    "2.3": {
        "description": "ASLR/DEP/CFG enabled.",
        "tests": [
            "test_bc_001_least_privilege_tauri_capabilities",
        ],
    },

    # Chapter 3: Data Storage
    "3.1": {
        "description": "Encrypted recovery containers.",
        "tests": [
            "test_rc_001_wrong_password_rejected",
            "test_rc_002_tampered_ciphertext_rejected",
            "test_rc_003_unbounded_kdf_params_rejected",
        ],
    },
    "3.2": {
        "description": "No plaintext secrets in storage.",
        "tests": [
            "test_lt_001_no_secrets_in_logs",
            "test_lt_002_no_secrets_in_temp_files",
            "test_lt_003_error_messages_no_secrets",
        ],
    },
    "3.3": {
        "description": "Secure deletion of temporary data.",
        "tests": [
            "test_lt_004_temp_file_cleanup",
        ],
    },

    # Chapter 4: Code Quality
    "4.1": {
        "description": "No unsafe patterns in code.",
        "tests": [
            "test_bc_003_forbidden_patterns_not_in_code",
        ],
    },
    "4.2": {
        "description": "FFI boundaries validated.",
        "tests": [
            "test_bc_001_least_privilege_tauri_capabilities",
        ],
    },
    "4.3": {
        "description": "Panic handling implemented.",
        "tests": [
            "test_lt_003_error_messages_no_secrets",
        ],
    },

    # Chapter 5: Cryptography
    "5.1": {
        "description": "AES-GCM used for encryption.",
        "tests": [
            "test_rc_001_wrong_password_rejected",
            "test_rc_002_tampered_ciphertext_rejected",
        ],
    },
    "5.2": {
        "description": "Argon2id used for key derivation.",
        "tests": [
            "test_rc_003_unbounded_kdf_params_rejected",
            "test_rc_005_nonce_salt_uniqueness_enforced",
        ],
    },
    "5.3": {
        "description": "SHA-256 used for hashing.",
        "tests": [
            "test_rc_004_auth_before_parsing_rejected",
            "test_rc_006_replay_attack_rejected",
        ],
    },

    # Chapter 6: Network
    "6.1": {
        "description": "No network during processing.",
        "tests": [
            "test_bc_004_no_outbound_connections",
            "test_nb_001_no_outbound_during_processing",
            "test_nb_003_no_network_in_import",
        ],
    },
    "6.2": {
        "description": "Offline verification works.",
        "tests": [
            "test_nb_002_offline_bundle_check",
        ],
    },
}

# =============================================================================
# Test to Requirement ID Mapping
# =============================================================================

TEST_TO_REQUIREMENT = {
    # File System Tests
    "test_fs_001_original_file_protection_unchanged": ["FS-001", "V5.2", "V12.2"],
    "test_fs_002_path_traversal_rejected": ["FS-002", "V5.2", "V12.2", "1.3"],
    "test_fs_003_windows_reserved_names_rejected": ["FS-003", "V5.2", "V12.2"],
    "test_fs_004_zip_bomb_rejected": ["FS-004", "V5.2", "V12.3"],
    "test_fs_004_valid_docx_with_oversize_member_rejected": ["FS-004", "V5.2", "V12.3"],
    "test_fs_005_symlink_rejected": ["FS-005", "V5.2", "V12.2"],
    "test_fs_006_path_separator_injection_rejected": ["FS-006", "V5.2", "V12.2", "1.3"],

    # Rule/Preset/Settings Input Tests
    "test_rs_001_invalid_pattern_rejected": ["RS-001", "V4.1"],
    "test_rs_002_oversized_pattern_rejected": ["RS-002", "V4.1"],
    "test_rs_003_redos_candidate_handled": ["RS-003", "V4.1"],
    "test_rs_004_unknown_fields_rejected": ["RS-004", "V4.1"],
    "test_rs_005_wrong_types_rejected": ["RS-005", "V4.1"],
    "test_rs_006_empty_pattern_rejected": ["RS-006", "V4.1"],

    # File Import/Export Tests
    "test_fe_001_extension_signature_mismatch_rejected": ["FE-001", "V4.3", "V12.1"],
    "test_fe_002_polyglot_document_rejected": ["FE-002", "V4.3", "V12.1"],
    "test_fe_003_truncated_malformed_document_handled": ["FE-003", "V4.3", "V12.1"],
    "test_fe_004_zip_bomb_in_import_rejected": ["FE-004", "V4.3", "V12.3"],
    "test_fe_005_windows_reserved_names_import": ["FE-005", "V4.3", "V12.2"],
    "test_fe_006_path_traversal_in_import_rejected": ["FE-006", "V4.3", "V12.2", "1.3"],
    "test_fe_007_truncated_zips_rejected": ["FE-007", "V4.3", "V12.3"],

    # Recovery Container Tests
    "test_rc_001_wrong_password_rejected": ["RC-001", "V7.1", "V5.1", "3.1", "5.1"],
    "test_rc_002_tampered_ciphertext_rejected": ["RC-002", "V7.1", "V5.1", "3.1", "5.1"],
    "test_rc_003_unbounded_kdf_params_rejected": ["RC-003", "V7.2", "V5.1", "3.1", "5.2"],
    "test_rc_004_auth_before_parsing_rejected": ["RC-004", "V7.3", "V5.1", "5.3"],
    "test_rc_005_nonce_salt_uniqueness_enforced": ["RC-005", "V7.2", "V7.4", "V5.1", "3.1", "5.2"],
    "test_rc_006_replay_attack_rejected": ["RC-006", "V7.3", "V7.4", "V5.1", "5.3"],
    "test_rc_007_cross_document_recovery_rejected": ["RC-007", "V7.4", "V5.1"],

    # Logs/Temp Files/Settings Tests
    "test_lt_001_no_secrets_in_logs": ["LT-001", "V9.1", "3.2"],
    "test_lt_002_no_secrets_in_temp_files": ["LT-002", "V9.2", "3.2"],
    "test_lt_003_error_messages_no_secrets": ["LT-003", "V9.1", "3.2", "4.3"],
    "test_lt_004_temp_file_cleanup": ["LT-004", "V9.3", "3.3"],

    # Webview/Document Preview Tests
    "test_wp_001_csp_header_present": ["WP-001", "V14.1", "V4.2"],
    "test_wp_002_script_execution_prevention": ["WP-002", "V14.2", "V4.2"],
    "test_wp_003_capability_set_restricted": ["WP-003", "V14.3"],

    # Build/Configuration Tests
    "test_bc_001_least_privilege_tauri_capabilities": ["BC-001", "V13.1", "1.1", "1.2", "2.3", "4.2"],
    "test_bc_002_devtools_shell_absence": ["BC-002", "V13.1", "1.1", "2.1", "2.2"],
    "test_bc_003_forbidden_patterns_not_in_code": ["BC-003", "V13.1", "1.2", "4.1"],
    "test_bc_004_no_outbound_connections": ["BC-004", "V13.2", "V11.1", "1.2", "6.1"],

    # Network Behavior Tests
    "test_nb_001_no_outbound_during_processing": ["NB-001", "V11.1", "6.1"],
    "test_nb_002_offline_bundle_check": ["NB-002", "V11.2", "6.2"],
    "test_nb_003_no_network_in_import": ["NB-003", "V11.1", "6.1"],
    # ZIP bomb and resource limit tests
    "test_zz_001_zip_bomb_rejected": ["ZIPBOMB-001", "V5.2", "V12.3"],
    "test_zz_002_zip_bomb_timeout_enforced": ["ZIPBOMB-002", "V5.2", "V12.3"],
    "test_zz_003_resource_limits_enforced": ["ZIPBOMB-003", "V5.2", "V12.3"],
}

# =============================================================================
# Requirement to Test Mapping
# =============================================================================

REQUIREMENT_TO_TESTS = {
    "FS-001": ["test_fs_001_original_file_protection_unchanged"],
    "FS-002": ["test_fs_002_path_traversal_rejected"],
    "FS-003": ["test_fs_003_windows_reserved_names_rejected"],
    "FS-004": ["test_fs_004_zip_bomb_rejected", "test_fs_004_valid_docx_with_oversize_member_rejected"],
    "FS-005": ["test_fs_005_symlink_rejected"],
    "FS-006": ["test_fs_006_path_separator_injection_rejected"],
    "RS-001": ["test_rs_001_invalid_pattern_rejected"],
    "RS-002": ["test_rs_002_oversized_pattern_rejected"],
    "RS-003": ["test_rs_003_redos_candidate_handled"],
    "RS-004": ["test_rs_004_unknown_fields_rejected"],
    "RS-005": ["test_rs_005_wrong_types_rejected"],
    "RS-006": ["test_rs_006_empty_pattern_rejected"],
    "FE-001": ["test_fe_001_extension_signature_mismatch_rejected"],
    "FE-002": ["test_fe_002_polyglot_document_rejected"],
    "FE-003": ["test_fe_003_truncated_malformed_document_handled"],
    "FE-004": ["test_fe_004_zip_bomb_in_import_rejected"],
    "FE-005": ["test_fe_005_windows_reserved_names_import"],
    "FE-006": ["test_fe_006_path_traversal_in_import_rejected"],
    "FE-007": ["test_fe_007_truncated_zips_rejected"],
    "RC-001": ["test_rc_001_wrong_password_rejected"],
    "RC-002": ["test_rc_002_tampered_ciphertext_rejected"],
    "RC-003": ["test_rc_003_unbounded_kdf_params_rejected"],
    "RC-004": ["test_rc_004_auth_before_parsing_rejected"],
    "RC-005": ["test_rc_005_nonce_salt_uniqueness_enforced"],
    "RC-006": ["test_rc_006_replay_attack_rejected"],
    "RC-007": ["test_rc_007_cross_document_recovery_rejected"],
    "LT-001": ["test_lt_001_no_secrets_in_logs"],
    "LT-002": ["test_lt_002_no_secrets_in_temp_files"],
    "LT-003": ["test_lt_003_error_messages_no_secrets"],
    "LT-004": ["test_lt_004_temp_file_cleanup"],
    "WP-001": ["test_wp_001_csp_header_present"],
    "WP-002": ["test_wp_002_script_execution_prevention"],
    "WP-003": ["test_wp_003_capability_set_restricted"],
    "BC-001": ["test_bc_001_least_privilege_tauri_capabilities"],
    "BC-002": ["test_bc_002_devtools_shell_absence"],
    "BC-003": ["test_bc_003_forbidden_patterns_not_in_code"],
    "BC-004": ["test_bc_004_no_outbound_connections"],
    "NB-001": ["test_nb_001_no_outbound_during_processing"],
    "NB-002": ["test_nb_002_offline_bundle_check"],
    "NB-003": ["test_nb_003_no_network_in_import"],
    "ZIPBOMB-001": ["test_zz_001_zip_bomb_rejected"],
    "ZIPBOMB-002": ["test_zz_002_zip_bomb_timeout_enforced"],
    "ZIPBOMB-003": ["test_zz_003_resource_limits_enforced"],
}

# =============================================================================
# Coverage Summary
# =============================================================================

COVERAGE_SUMMARY = {
    "total_tests": len(TEST_TO_REQUIREMENT),
    "asvs_areas_covered": len(ASVS_MAPPING),
    "tcasvs_areas_covered": len(TCASVS_MAPPING),
    "requirements_covered": len(REQUIREMENT_TO_TESTS),
    "test_categories": {
        "file_system": 6,
        "rule_preset_settings": 6,
        "file_import_export": 7,
        "recovery_container": 7,
        "logs_temp_files": 4,
        "webview_preview": 3,
        "build_configuration": 4,
        "network_behavior": 3,
    },
}



# =============================================================================
# Helper Functions
# =============================================================================

def get_tests_for_asvs_section(section: str) -> list[str]:
    """Get all test names for a given ASVS section."""
    return ASVS_MAPPING.get(section, {}).get("tests", [])


def get_tests_for_tcasvs_section(section: str) -> list[str]:
    """Get all test names for a given TCASVS section."""
    return TCASVS_MAPPING.get(section, {}).get("tests", [])


def get_requirements_for_test(test_name: str) -> list[str]:
    """Get all requirement IDs for a given test."""
    return TEST_TO_REQUIREMENT.get(test_name, [])


def get_tests_for_requirement(req_id: str) -> list[str]:
    """Get all test names for a given requirement ID."""
    return REQUIREMENT_TO_TESTS.get(req_id, [])


def get_coverage_report() -> dict:
    """Generate a coverage report."""
    return {
        "summary": COVERAGE_SUMMARY,
        "asvs_mapping": ASVS_MAPPING,
        "tcasvs_mapping": TCASVS_MAPPING,
        "test_to_requirement": TEST_TO_REQUIREMENT,
        "requirement_to_tests": REQUIREMENT_TO_TESTS,
    }


# =============================================================================
# Pytest Tests for Matrix Validation
# =============================================================================

@pytest.mark.security
@pytest.mark.requirement("MATRIX-VALIDATION")
def test_matrix_all_tests_have_requirements():
    """Verify every test in the comprehensive file has a requirement mapping."""
    # This test validates that the matrix is complete
    # The actual test names are defined in test_security_comprehensive.py
    # This is a meta-test to ensure traceability
    all_test_names = set(TEST_TO_REQUIREMENT.keys())
    all_req_tests = set()
    for tests in REQUIREMENT_TO_TESTS.values():
        all_req_tests.update(tests)

    # Every test should have at least one requirement
    for test_name in all_test_names:
        reqs = TEST_TO_REQUIREMENT.get(test_name, [])
        assert reqs, f"Test {test_name} has no requirement mapping"

    # Every requirement should have at least one test
    for req_id, tests in REQUIREMENT_TO_TESTS.items():
        assert tests, f"Requirement {req_id} has no tests"


@pytest.mark.security
@pytest.mark.requirement("MATRIX-VALIDATION")
def test_matrix_asvs_coverage_complete():
    """Verify ASVS mapping covers all expected areas."""
    expected_asvs_sections = {
        "V4.1", "V4.2", "V4.3",
        "V5.1", "V5.2", "V5.3",
        "V7.1", "V7.2", "V7.3", "V7.4",
        "V9.1", "V9.2", "V9.3",
        "V11.1", "V11.2",
        "V12.1", "V12.2", "V12.3",
        "V13.1", "V13.2",
        "V14.1", "V14.2", "V14.3",
    }

    mapped_sections = set(ASVS_MAPPING.keys())
    missing = expected_asvs_sections - mapped_sections
    assert not missing, f"Missing ASVS sections in mapping: {missing}"


@pytest.mark.security
@pytest.mark.requirement("MATRIX-VALIDATION")
def test_matrix_tcasvs_coverage_complete():
    """Verify TCASVS mapping covers all expected areas."""
    expected_tcasvs_sections = {
        "1.1", "1.2", "1.3",
        "2.1", "2.2", "2.3",
        "3.1", "3.2", "3.3",
        "4.1", "4.2", "4.3",
        "5.1", "5.2", "5.3",
        "6.1", "6.2",
    }

    mapped_sections = set(TCASVS_MAPPING.keys())
    missing = expected_tcasvs_sections - mapped_sections
    assert not missing, f"Missing TCASVS sections in mapping: {missing}"


@pytest.mark.security
@pytest.mark.requirement("MATRIX-VALIDATION")
def test_matrix_names_match_the_real_security_tests():
    """The matrix lists exactly the tests that test_security_comprehensive.py defines.

    The other matrix tests only compare this file's tables with each other, so a
    renamed, added or deleted security test went unnoticed.
    """
    source = Path(__file__).with_name("test_security_comprehensive.py")
    real = {
        node.name
        for node in ast.walk(ast.parse(source.read_text(encoding="utf-8")))
        if isinstance(node, ast.FunctionDef) and node.name.startswith("test_")
    }
    mapped = set(TEST_TO_REQUIREMENT)
    for tests in REQUIREMENT_TO_TESTS.values():
        mapped.update(tests)
    assert real - mapped == set(), "security tests missing from the matrix"
    assert mapped - real == set(), "matrix names with no such test"


if __name__ == "__main__":
    # Print coverage report
    import json
    report = get_coverage_report()
    print(json.dumps(report["summary"], indent=2))