/**
 * Requirement: D-150. Redacted shows what the export would write, rebuilt when
 * the rules change; Original shows a Word file with its layout, asking for its
 * bytes only while it is shown.
 * Technique: requirements_based_testing
 * Oracle: Independent - DOM text and the calls made to the backend
 * Synthetic data: synthetic text only
 */
import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import {
  buildRedactedPreview,
  readOriginalDocx,
  type RedactedPreview,
} from "../../services/documentService";
import { useDocumentStore } from "../../stores/documentStore";
import { useRuleStore } from "../../stores/ruleStore";
import { DocumentPreview, REBUILD_DELAY_MS } from "./DocumentPreview";

vi.mock("../../services/documentService", async (original) => ({
  ...(await original<typeof import("../../services/documentService")>()),
  buildRedactedPreview: vi.fn(),
  readOriginalDocx: vi.fn(),
}));
vi.mock("./WordPage", () => ({
  WordPage: ({ base64 }: { base64: string }) => <div data-testid="word">{base64}</div>,
}));

const build = vi.mocked(buildRedactedPreview);
const original = vi.mocked(readOriginalDocx);

const text = (content: string): RedactedPreview => ({
  generation: 1,
  kind: "text",
  docx_base64: null,
  segments: [{ segment_id: "s1", segment_type: "text", page: 1, content }],
});

const open = (fileType: string) =>
  act(() => {
    useDocumentStore.setState({
      sourcePath: `C:/synthetic/a.${fileType}`,
      outputPath: null,
      fileName: `a.${fileType}`,
      fileType,
      fileSize: 100,
      preview: text("Call ••••• today"),
      previewIsSource: true,
      loadPreview: vi.fn(async () => {}),
    } as never);
    useRuleStore.setState({ matches: [], warnings: [], activeRules: [] } as never);
  });

/** Let the rebuild delay pass. */
const settle = async () => {
  await act(async () => {
    vi.advanceTimersByTime(REBUILD_DELAY_MS);
  });
};
const click = async (name: string) => {
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name }));
  });
  await settle();
};

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  build.mockReset();
  original.mockReset();
  open("txt");
});

describe("DocumentPreview print preview", () => {
  it("Redacted shows the document with its tags", async () => {
    build.mockResolvedValue(text("Call [RDT-NOUN-0001] today"));
    render(<DocumentPreview />);
    await click("Redacted");
    expect(build).toHaveBeenCalledTimes(1);
    expect(build.mock.calls[0]![0].output_path).toBe("preview.txt");
    expect(screen.getByText("[RDT-NOUN-0001]")).toBeInTheDocument();
  });

  it("a rule change rebuilds, and a late answer for the old rules is dropped", async () => {
    let answerOld: (value: RedactedPreview) => void = () => {};
    build.mockImplementationOnce(() => new Promise((resolve) => (answerOld = resolve)));
    build.mockResolvedValueOnce(text("new [RDT-NOUN-0002]"));
    render(<DocumentPreview />);
    await click("Redacted");
    await act(async () => {
      useRuleStore.setState({ activeRules: [{ id: "r" }] } as never);
    });
    await settle();
    expect(build).toHaveBeenCalledTimes(2);
    await act(async () => answerOld(text("old [RDT-NOUN-0001]")));
    expect(screen.getByText("[RDT-NOUN-0002]")).toBeInTheDocument();
    expect(screen.queryByText("[RDT-NOUN-0001]")).not.toBeInTheDocument();
  });

  it("redrawing boxes rebuilds the redacted view", async () => {
    build.mockResolvedValue(text("Call [RDT-NOUN-0001] today"));
    const { rerender } = render(<DocumentPreview regionsVersion={0} />);
    await click("Redacted");
    expect(build).toHaveBeenCalledTimes(1);
    await act(async () => {
      rerender(<DocumentPreview regionsVersion={1} />);
    });
    await settle();
    expect(build).toHaveBeenCalledTimes(2);
  });

  it("waits for a run of changes to end, then builds once", async () => {
    build.mockResolvedValue(text("Call [RDT-NOUN-0001] today"));
    render(<DocumentPreview />);
    await click("Redacted");
    for (let rule = 0; rule < 3; rule += 1) {
      await act(async () => {
        useRuleStore.setState({ activeRules: [{ id: `r${rule}` }] } as never);
      });
    }
    await settle();
    expect(build).toHaveBeenCalledTimes(2);
  });

  it("a failed build shows its reason", async () => {
    build.mockRejectedValue(new Error("At least one enabled rule is required before redacting."));
    render(<DocumentPreview />);
    await click("Redacted");
    expect(screen.getByRole("alert")).toHaveTextContent("At least one enabled rule");
  });

  it("Original asks for a Word file's bytes only while it is shown", async () => {
    open("docx");
    original.mockResolvedValue("T1JJR0lOQUw=");
    build.mockResolvedValue({
      generation: 1,
      kind: "docx",
      docx_base64: "UkVEQUNURUQ=",
      segments: [],
    });
    render(<DocumentPreview />);
    await act(async () => {});
    expect(original).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("word")).toHaveTextContent("T1JJR0lOQUw=");
    await click("Redacted");
    expect(screen.getByTestId("word")).toHaveTextContent("UkVEQUNURUQ=");
    expect(screen.queryByText("T1JJR0lOQUw=")).not.toBeInTheDocument();
  });
});
