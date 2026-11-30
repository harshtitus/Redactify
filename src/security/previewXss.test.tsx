/** Document preview XSS prevention tests per TCASVS.
 *  Tests script execution prevention, iframe sandboxing, and hostile markup rendering.
 *
 * Requirement: SEC-017 to SEC-020
 * Technique: requirements_based_testing, boundary_value_analysis, error_guessing
 *  Oracle: Independent - verifies behavior via DOM state
 */

import { describe, test, expect, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { DocumentPreview } from "../components/DocumentPreview/DocumentPreview";
import { useDocumentStore } from "../stores/documentStore";
import { useRuleStore } from "../stores/ruleStore";
// Technique: error_guessing
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning, error_guessing
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state


describe("Preview XSS Prevention", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    // Set up document store with hostile content
    useDocumentStore.setState({
      sourcePath: "/test/TEST_FILE.pdf",
      fileName: "TEST_FILE.pdf",
      fileType: "pdf",
      fileSize: 1024,
      pageCount: 1,
      warnings: [],
      preview: {
        filename: "TEST_FILE.pdf",
        segments: [
          {
            segment_id: "seg-1",
            segment_type: "text",
            page: 1,
            content: "<p>Hello</p><script>alert('xss')</script><p>World</p>",
          },
        ],
      },
      outputPath: null,
    });
    useRuleStore.setState({
      activeRules: [],
      presets: [],
      enabledPresets: [],
      matches: [],
      warnings: [],
    });
  });

  // Requirement: SEC-017
  // Technique: requirements_based_testing
  // Oracle: Independent - verifies DOM elements and text content via screen queries
  test('SEC-017: script tags are rendered as text, not executed', () => {
    // Arrange: render DocumentPreview with hostile content
    render(<DocumentPreview />);

    // Assert: content is rendered as text, not HTML
    const content = screen.getByText(/Hello/);
    expect(content).toBeInTheDocument();
    // The script tag should appear as text (<script>), not as executable element
    const bodyText = document.body.textContent ?? "";
    expect(bodyText).toContain("<script>");
    // No actual script elements in DOM
    const scripts = document.querySelectorAll("script");
    expect(scripts).toHaveLength(0);
  });

  // Requirement: SEC-018
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies DOM elements and text content via screen queries
  test('SEC-018: event handlers are rendered as text, not executed', () => {
    // Arrange: update preview with event handlers
    useDocumentStore.setState({
      preview: {
        filename: "TEST_FILE.pdf",
        segments: [
          {
            segment_id: "seg-1",
            segment_type: "text",
            page: 1,
            content: "<img onerror='alert(1)' src='x'/><img onload='alert(2)' src='data:image/png;base64,abc'/>",
          },
        ],
      },
    });

    // Render preview
    render(<DocumentPreview />);

    // Assert: event handlers appear as text, not as executable attributes
    const bodyText = document.body.textContent ?? "";
    expect(bodyText).toContain("<img");
    expect(bodyText).toContain("onerror");
    expect(bodyText).toContain("onload");
    // No actual img elements with event handlers in DOM
    const imgs = document.querySelectorAll("img");
    expect(imgs).toHaveLength(0);
  });

  // Requirement: SEC-019
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies DOM elements and text content via screen queries
  test('SEC-019: javascript: URLs are rendered as text, not executed', () => {
    // Arrange: update preview with javascript: URL
    useDocumentStore.setState({
      preview: {
        filename: "TEST_FILE.pdf",
        segments: [
          {
            segment_id: "seg-1",
            segment_type: "text",
            page: 1,
            content: "<a href='javascript:alert(1)'>click me</a>",
          },
        ],
      },
    });

    // Render preview
    render(<DocumentPreview />);

    // Assert: javascript: URLs appear as text, not as clickable links
    const bodyText = document.body.textContent ?? "";
    expect(bodyText).toContain("<a");
    expect(bodyText).toContain("javascript:");
    // No actual anchor elements in DOM
    const links = document.querySelectorAll("a");
    expect(links).toHaveLength(0);
  });

  // Requirement: SEC-020
  // Technique: error_guessing
  // Oracle: Independent - verifies DOM elements and text content via screen queries
  test('SEC-020: hostile markup is rendered as text, not executed', () => {
    // Arrange: update preview with complex hostile markup
    useDocumentStore.setState({
      preview: {
        filename: "TEST_FILE.pdf",
        segments: [
          {
            segment_id: "seg-1",
            segment_type: "text",
            page: 1,
            content: "<svg onload='alert(1)'><img src=x onerror='alert(2)'><span style='expression(alert(3))'></span>",
          },
        ],
      },
    });

    // Render preview
    render(<DocumentPreview />);

    // Assert: hostile markup appears as text, not as executable elements
    const bodyText = document.body.textContent ?? "";
    expect(bodyText).toContain("<svg");
    expect(bodyText).toContain("onload");
    expect(bodyText).toContain("onerror");
    expect(bodyText).toContain("expression");
    // No actual SVG or img elements in preview content area
    const previewContent = document.querySelector(".preview__content");
    const svgs = previewContent?.querySelectorAll("svg") ?? [];
    const imgs = previewContent?.querySelectorAll("img") ?? [];
    expect(svgs).toHaveLength(0);
    expect(imgs).toHaveLength(0);
  });

  // Requirement: SEC-017
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies DOM elements via screen queries
  test('SEC-017: no script elements exist in preview DOM', () => {
    // Arrange: render DocumentPreview with hostile content
    render(<DocumentPreview />);

    // Assert: no script elements in DOM
    const scripts = document.querySelectorAll("script");
    expect(scripts).toHaveLength(0);
  });

  // Requirement: SEC-018
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies DOM elements via screen queries
  test('SEC-018: no iframe elements exist in preview DOM', () => {
    // Arrange: render DocumentPreview
    render(<DocumentPreview />);

    // Assert: no iframe elements in DOM
    const iframes = document.querySelectorAll("iframe");
    expect(iframes).toHaveLength(0);
  });

    // Requirement: SEC-024
    // Technique: error_guessing
    // Oracle: Independent - verifies DOM elements via screen queries
    test('SEC-024: data: URLs with script content are rendered as text, not executed', () => {
      // Arrange: update preview with data: URL containing script
      useDocumentStore.setState({
        preview: {
          filename: "TEST_FILE.pdf",
          segments: [
            {
              segment_id: "seg-1",
              segment_type: "text",
              page: 1,
              content: "<a href=\"data:text/html,<script>alert('xss')</script>\">click me</a>",
            },
          ],
        },
      });

      // Render preview
      render(<DocumentPreview />);

      // Assert: data: URLs with script content appear as text, not as clickable links
      const bodyText = document.body.textContent ?? "";
      expect(bodyText).toContain("<a");
      expect(bodyText).toContain("data:text/html");
      expect(bodyText).toContain("<script>");
      // No actual anchor elements in DOM
      const links = document.querySelectorAll("a");
      expect(links).toHaveLength(0);
    });
});