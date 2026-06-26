/**
 * Selection comparator for soundness shadow validation.
 *
 * This is the single function whose correctness the soundness number depends on.
 * It determines whether soll's test selection was sound (selected a superset of
 * the tests that actually flipped) and computes pruning efficiency.
 *
 * # Superset semantics
 *
 * - **Sound**: Every test that flipped is in the selected set. Over-selection
 *   (selecting tests that didn't flip) is OK and expected — soll's conservative
 *   approximation will select upstream dependents even if they don't actually
 *   execute the changed code. Under-selection (missing a flip) is the violation.
 * - **Misses**: Flip IDs that are NOT in the selected set, sorted and deduped.
 *   These represent real test coverage gaps that would cause a false negative
 *   in CI if the change were deployed.
 *
 * # Dedupe decision
 *
 * Both `selected` and `flips` arrays are deduped before processing:
 * - Selected is deduped to compute the invariant check and pruning fraction
 *   accurately. A duplicated ID in the input should not inflate the selected
 *   count, which would understate pruning efficiency or falsely trip the
 *   invariant check.
 * - Flips is deduped defensively (though the upstream flip computer should
 *   already guarantee uniqueness) so the miss list is canonical.
 *
 * # Invariant check
 *
 * If the deduped selected count exceeds totalTests, that means the ID universes
 * disagree — soll selected a test ID that doesn't exist in the ground truth
 * test suite. Every downstream metric (soundness, pruning fraction) would be
 * poisoned, so we fail loudly with a clear error message.
 * Flips containing IDs outside the test universe are treated conservatively as misses, not errors — the invariant only checks count overflow, not ID membership.
 */

export interface CompareInput {
  selected: string[];
  flips: string[];
  totalTests: number;
}

export interface CompareResult {
  sound: boolean;
  misses: string[];
  prunedFraction: number;
}

export function compareSelection(input: CompareInput): CompareResult {
  const { flips, totalTests } = input;

  const selectedSet = new Set(input.selected);
  const dedupedSelectedCount = selectedSet.size;

  if (dedupedSelectedCount > totalTests) {
    throw new Error(
      `Invariant violation: selected count (${dedupedSelectedCount}) exceeds total tests (${totalTests})`,
    );
  }

  const flipSet = new Set(flips);
  const misses: string[] = [];

  for (const flip of flipSet) {
    if (!selectedSet.has(flip)) {
      misses.push(flip);
    }
  }

  misses.sort();

  const sound = misses.length === 0;

  const prunedFraction =
    totalTests === 0 ? 0 : (totalTests - dedupedSelectedCount) / totalTests;

  return { sound, misses, prunedFraction };
}
