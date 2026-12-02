/**
 * The keyboard contract of a modal dialog (WAI-ARIA Authoring Practices,
 * "Dialog (Modal) Pattern"; WCAG 2.1.2 No Keyboard Trap, 2.4.3 Focus Order).
 *
 *   - Focus moves into the dialog when it opens, and returns to the control that
 *     opened it when it closes.
 *   - Tab and Shift+Tab cycle inside the dialog rather than leaving it.
 *   - Escape closes it.
 *
 * `ConfirmDialog` implements this for itself and starts focus on its Cancel
 * button on purpose. The larger dialogs (settings, recovery, AI-assisted
 * restore) share this hook instead.
 *
 * Initial focus goes to the dialog container rather than to its first field.
 * Several of these dialogs act when a field loses focus (the AI-assisted dialog
 * reconciles on blur), so landing in a field would arm that behaviour before the
 * user had done anything.
 *
 * The key handler is attached to the dialog element, not to `document`, so a
 * `ConfirmDialog` opened from inside one of these dialogs (a sibling in the DOM)
 * handles its own Escape and does not also close the dialog beneath it.
 */

import { useEffect, useRef, type KeyboardEvent, type RefObject } from "react";

const FOCUSABLE = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled]):not([type='hidden'])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  "[tabindex]:not([tabindex='-1'])",
].join(",");

/** The focusable descendants of `root` that are actually rendered. */
export function focusableWithin(root: HTMLElement): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
    (element) => element.getAttribute("aria-hidden") !== "true" && !element.hidden,
  );
}

export interface ModalBehaviour {
  /** Attach to the element with `role="dialog"`; it must also take `tabIndex={-1}`. */
  ref: RefObject<HTMLDivElement>;
  /** Attach to the same element. */
  onKeyDown: (event: KeyboardEvent<HTMLDivElement>) => void;
}

export function useModalBehaviour(onClose: () => void): ModalBehaviour {
  const ref = useRef<HTMLDivElement>(null);
  const opener = useRef<Element | null>(null);

  useEffect(() => {
    opener.current = document.activeElement;
    ref.current?.focus();
    return () => {
      const target = opener.current as HTMLElement | null;
      // The opener may have been removed while the dialog was open.
      if (target !== null && target.isConnected) target.focus?.();
    };
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>): void => {
    if (event.key === "Escape") {
      event.stopPropagation();
      onClose();
      return;
    }
    if (event.key !== "Tab") return;

    const root = ref.current;
    if (root === null) return;
    const items = focusableWithin(root);
    if (items.length === 0) {
      // Nothing to move to: keep focus on the container.
      event.preventDefault();
      root.focus();
      return;
    }

    const first = items[0] as HTMLElement;
    const last = items[items.length - 1] as HTMLElement;
    const active = document.activeElement;
    const outside = active === root || !root.contains(active);

    if (event.shiftKey && (active === first || outside)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && (active === last || outside)) {
      event.preventDefault();
      first.focus();
    }
  };

  return { ref, onKeyDown };
}
