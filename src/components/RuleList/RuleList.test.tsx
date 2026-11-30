// src/components/RuleList/RuleList.test.tsx
/**
 * Requirement: FR-020
 * Technique: requirements_based_testing, equivalence_partitioning, state_transition_testing, boundary_value_analysis
 * Oracle: Independent - verifies behavior via DOM state
 */

import { render, screen, act, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { RuleList } from './RuleList';
import { useRuleStore } from '../../stores/ruleStore';
import { createRuleDraft } from '../../types/rules';
import type { MatchResult } from '../../types/redaction';
// Technique: equivalence_partitioning
// Oracle: Independent - verifies output via independent text comparison
// Technique: equivalence_partitioning
// Synthetic data: TEST_SECRET, FAKE-, synthetic@example, TEST_

// assert verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state

// Oracle: Independent - verifies behavior via DOM state


describe('RuleList', () => {
  // Requirement: FR-020
  // Technique: boundary_value_analysis
  // Oracle: Independent - verifies empty state text via screen query
  test('RED-001: renders empty state when no rules', () => {
    render(<RuleList />);

    expect(screen.getByText(/no rules yet/i)).toBeInTheDocument();
  });

  // Requirement: FR-020
  // Technique: equivalence_partitioning
  // Oracle: Independent - verifies list role via screen query
  test('RED-001: renders with active rules', async () => {
    // Add a rule to the store
    await act(async () => {
      await useRuleStore.getState().addRule(createRuleDraft('TEST_SECRET_ALPHA', false, 'SSN'));
    });

    // Wait for the store to update
    await waitFor(() => {
      expect(useRuleStore.getState().activeRules.length).toBeGreaterThan(0);
    });

    // The RuleList component reads from the store directly, so we need to render after the store is updated
    render(<RuleList filters={{ query: 'TEST_SECRET_ALPHA' }} />);

    // The list has aria-label="Configured redaction rules"
    expect(screen.getByLabelText(/configured redaction rules/i)).toBeInTheDocument();
  });
});

// Requirement: FR-006 (rule list), UI spec section 36 (confirmation for destructive actions)
// Technique: state_transition_testing, equivalence_partitioning
// Oracle: Independent - verifies DOM order, DOM text and store calls
// Synthetic data: TEST_SECRET_ALPHA, TEST_SECRET_BETA, FAKE-0000
describe('RuleList rows, sorting and removal', () => {
  const ruleA = { ...createRuleDraft('TEST_SECRET_ALPHA', false), id: 'rule-a' };
  const ruleB = { ...createRuleDraft('TEST_SECRET_BETA', false), id: 'rule-b' };
  const ruleC = {
    ...createRuleDraft('FAKE-0000', false),
    id: 'rule-c',
    match_type: 'regex' as const,
    category: 'pii' as const,
  };
  const match = (ruleId: string) => ({ rule_id: ruleId }) as unknown as MatchResult;
  let removeRule: ReturnType<typeof vi.fn>;
  let original: ReturnType<typeof useRuleStore.getState>;

  beforeEach(() => {
    original = useRuleStore.getState();
    removeRule = vi.fn().mockResolvedValue(undefined);
    useRuleStore.setState({
      activeRules: [ruleA, ruleB, ruleC],
      // A: 1 match, B: 3 matches, C: 0 matches.
      matches: [match('rule-a'), match('rule-b'), match('rule-b'), match('rule-b')],
      removeRule,
    });
  });

  afterEach(() => {
    useRuleStore.setState(original, true);
  });

  const patterns = () =>
    within(screen.getByRole('list', { name: /configured redaction rules/i }))
      .getAllByRole('listitem')
      .map((item) => item.querySelector('.rule__pattern')?.textContent);

  test('shows a "type • category" subtitle for each rule', () => {
    render(<RuleList />);
    expect(screen.getByText('regex • pii')).toBeInTheDocument();
    expect(screen.getAllByText('literal • custom')).toHaveLength(2);
  });

  test('keeps configured order until sort-by-matches is pressed, then sorts descending', async () => {
    const user = userEvent.setup();
    render(<RuleList />);
    expect(patterns()).toEqual(['TEST_SECRET_ALPHA', 'TEST_SECRET_BETA', 'FAKE-0000']);

    const sort = screen.getByRole('button', { name: /matches/i });
    expect(sort).toHaveAttribute('aria-pressed', 'false');
    await user.click(sort);

    expect(sort).toHaveAttribute('aria-pressed', 'true');
    expect(patterns()).toEqual(['TEST_SECRET_BETA', 'TEST_SECRET_ALPHA', 'FAKE-0000']);

    await user.click(sort);
    expect(patterns()).toEqual(['TEST_SECRET_ALPHA', 'TEST_SECRET_BETA', 'FAKE-0000']);
  });

  test('remove asks first; cancel keeps the rule', async () => {
    const user = userEvent.setup();
    render(<RuleList />);
    await user.click(screen.getByRole('button', { name: 'Remove TEST_SECRET_BETA' }));

    expect(screen.getByTestId('remove-rule-confirm')).toBeInTheDocument();
    expect(removeRule).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: /cancel/i }));
    expect(screen.queryByTestId('remove-rule-confirm')).not.toBeInTheDocument();
    expect(removeRule).not.toHaveBeenCalled();
  });

  test('remove confirmed calls the store with that rule id only', async () => {
    const user = userEvent.setup();
    render(<RuleList />);
    await user.click(screen.getByRole('button', { name: 'Remove TEST_SECRET_BETA' }));
    await user.click(screen.getByRole('button', { name: 'Remove' }));

    expect(removeRule).toHaveBeenCalledTimes(1);
    expect(removeRule).toHaveBeenCalledWith('rule-b');
    expect(screen.queryByTestId('remove-rule-confirm')).not.toBeInTheDocument();
  });
});