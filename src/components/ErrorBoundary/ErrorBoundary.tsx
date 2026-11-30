/**
 * Error boundary (PRD section 9.1).
 *
 * A render error anywhere in the tree unmounts the whole React tree, which in a
 * desktop window is indistinguishable from the application hanging: the user
 * sees an empty window with no explanation and no way back. This boundary
 * catches that error and shows what happened instead, so a defect is visible
 * and reportable rather than silent.
 *
 * It deliberately renders no document content: the error message comes from the
 * component that threw, and a redaction tool must not risk echoing a value it
 * was hiding.
 */

import { Component, type ReactNode } from "react";

interface ErrorBoundaryProps {
  children: ReactNode;
}

interface ErrorBoundaryState {
  error: Error | null;
}

export class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  override state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  override componentDidCatch(error: Error): void {
    // The error is shown to the user by `render`, and nothing is written to
    // storage or a log file: a redaction tool must not persist document-derived
    // text, and the repository forbids `console`.
    this.setState({ error });
  }

  override render(): ReactNode {
    const { error } = this.state;
    if (error === null) {
      return this.props.children;
    }

    return (
      <div className="app-error" role="alert">
        <h1>The interface stopped responding</h1>
        <p>
          A part of the window failed to render. Your document was not changed by this error, but
          any redaction already written stays where it was written.
        </p>
        <p className="muted">{error.message}</p>
        <button type="button" onClick={() => this.setState({ error: null })}>
          Try again
        </button>
      </div>
    );
  }
}
