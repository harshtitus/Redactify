/**
 * Optional features the Settings dialog can list (H5).
 *
 * The Settings dialog renders its "Optional features" section from this list,
 * so a feature that is added later is one new entry here rather than new dialog
 * markup. An entry is either:
 *
 *   - `planned`: the feature is not built. It is shown disabled with a
 *     "Planned" badge and the reason, so the dialog never offers a switch that
 *     does nothing and never claims a capability the application lacks.
 *   - `available`: the feature is built. It is shown as a switch bound to the
 *     `setting` it names.
 *
 * Nothing here is persisted. Persisting an `available` feature's switch needs a
 * field in the settings file, and the settings schema is specified by TRD 1.4
 * section 46, so adding that field is an owner decision (AGENTS.md rule 10).
 * Until then `FeatureStatus` has no value that renders an enabled switch for a
 * feature without one: see `isFeatureToggleable`.
 *
 * Offline rule: every feature listed here must run on this device. A feature
 * that needs a network connection does not belong in this application.
 */

export type FeatureStatus = "planned" | "available";

export interface FeatureDescriptor {
  /** Stable identifier, also the key a future setting would be stored under. */
  id: string;
  label: string;
  /** What the feature does, in the words a user would use. */
  description: string;
  status: FeatureStatus;
  /** Where the requirement is recorded (TRD section or deferral id). */
  reference: string;
  /**
   * For an `available` feature: the settings field its switch reads and writes.
   * Absent for a `planned` feature.
   */
  setting?: string;
}

export const FEATURES: ReadonlyArray<FeatureDescriptor> = [
  {
    id: "ai_assisted_filtering",
    label: "AI-assisted word filtering",
    description:
      "Finds names and other sensitive words with a model that runs on this device, and proposes them as rules to review, the way a preset adds rules. Nothing would be sent anywhere.",
    status: "planned",
    reference: "TRD 1.4 section 59.2.3 (DEF-16)",
  },
  {
    id: "signed_rule_packs",
    label: "Signed rule packs",
    description:
      "Imports a preset pack whose publisher can be verified, instead of an unsigned file you have to trust.",
    status: "planned",
    reference: "TRD 1.4 section 59.6 (DEF-17)",
  },
];

/**
 * Whether a feature's switch can be used.
 *
 * Only an `available` feature that names its setting. A descriptor that says
 * `available` without a `setting` is a mistake in this list, and rendering an
 * enabled switch for it would look applied and change nothing.
 */
export function isFeatureToggleable(feature: FeatureDescriptor): boolean {
  return feature.status === "available" && feature.setting !== undefined;
}
