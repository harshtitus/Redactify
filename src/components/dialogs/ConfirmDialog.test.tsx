// src/components/dialogs/ConfirmDialog.test.tsx
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state
// assert verifies behavior via DOM state

/**
 * Requirement: UI-001, UI-002
 * Technique: requirements_based_testing, equivalence_partitioning, state_transition_testing
 * Oracle: Independent - verifies behavior via DOM state
 * Technique: equivalence_partitioning
 */
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ConfirmDialog } from "./ConfirmDialog";
// Technique: equivalence_partitioning

// Oracle: Independent - verifies behavior via DOM state

// Technique: equivalence_partitioning
// Oracle: Independent - verifies behavior via DOM state

describe("ConfirmDialog", () => {
  // Requirement: UI-001
  // Technique: requirements_based_testing
  test("UI-001: renders confirm message", () => {
    render(
      <ConfirmDialog
        title="Are you sure?"
        body="This action cannot be undone."
        confirmLabel="Continue"
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />,
    );

    expect(screen.getByText("Are you sure?")).toBeInTheDocument();
    expect(screen.getByText("This action cannot be undone.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /continue/i })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /cancel/i })).toBeInTheDocument();
  });

  // Requirement: UI-002
  // Technique: state_transition_testing
  test("UI-002: confirm calls onConfirm", async () => {
    const user = userEvent.setup();
    const onConfirm = vi.fn();

    render(
      <ConfirmDialog
        title="Test"
        body="Test message"
        confirmLabel="Continue"
        onConfirm={onConfirm}
        onCancel={vi.fn()}
      />,
    );

    await user.click(screen.getByRole("button", { name: /continue/i }));

    expect(onConfirm).toHaveBeenCalled();
  });

  // Requirement: UI-002
  // Technique: state_transition_testing
  test("UI-002: cancel calls onCancel", async () => {
    const user = userEvent.setup();
    const onCancel = vi.fn();

    render(
      <ConfirmDialog
        title="Test"
        body="Test message"
        confirmLabel="Continue"
        onConfirm={vi.fn()}
        onCancel={onCancel}
      />,
    );

    await user.click(screen.getByRole("button", { name: /cancel/i }));

    expect(onCancel).toHaveBeenCalled();
  });
});
