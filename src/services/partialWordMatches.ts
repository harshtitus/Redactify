/**
 * Matches of a literal rule that fall INSIDE another word (owner decision D-76,
 * P4).
 *
 * A short pattern matched anywhere also hits longer words: `the` redacts part
 * of "their", "other" and "Furthermore" (84 extra words in test.docx). The
 * default stays "match anywhere"; this only lets the interface say so, with a
 * count and examples, and offer whole-word matching for that rule.
 *
 * Informational only. It never changes what a rule matches, and it runs on the
 * preview text of the open document, so it reflects what the user can see.
 */

import type { RedactionRule } from "../types/rules";

export interface PartialWordMatches {
  /** Occurrences where the pattern is part of a longer word. */
  count: number;
  /** Up to `limit` distinct words it is part of, in first-seen order. */
  examples: string[];
}

const WORD = /[\p{L}\p{N}_]/u;

function isWordChar(character: string | undefined): boolean {
  return character !== undefined && WORD.test(character);
}

/** Whether the warning applies to this rule at all. */
export function canMatchInsideWords(rule: RedactionRule): boolean {
  return rule.enabled && rule.match_type === "literal" && !rule.whole_word && rule.pattern !== "";
}

export function partialWordMatches(
  rule: RedactionRule,
  texts: readonly string[],
  limit = 3,
): PartialWordMatches {
  if (!canMatchInsideWords(rule)) return { count: 0, examples: [] };

  const needle = rule.case_sensitive ? rule.pattern : rule.pattern.toLowerCase();
  const examples: string[] = [];
  const seen = new Set<string>();
  let count = 0;

  for (const text of texts) {
    const haystack = rule.case_sensitive ? text : text.toLowerCase();
    let from = 0;
    for (;;) {
      const at = haystack.indexOf(needle, from);
      if (at < 0) break;
      const end = at + needle.length;
      from = end;
      const before = text[at - 1];
      const after = text[end];
      // A pattern that itself starts or ends mid-word is judged only at the
      // edges that are word characters.
      const insideBefore = isWordChar(needle[0]) && isWordChar(before);
      const insideAfter = isWordChar(needle[needle.length - 1]) && isWordChar(after);
      if (!insideBefore && !insideAfter) continue;

      count += 1;
      if (examples.length < limit) {
        let start = at;
        while (start > 0 && isWordChar(text[start - 1])) start -= 1;
        let stop = end;
        while (stop < text.length && isWordChar(text[stop])) stop += 1;
        const word = text.slice(start, stop);
        const key = word.toLowerCase();
        if (!seen.has(key)) {
          seen.add(key);
          examples.push(word);
        }
      }
    }
  }
  return { count, examples };
}
