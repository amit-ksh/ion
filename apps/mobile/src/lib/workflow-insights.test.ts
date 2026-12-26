import { expect, test } from 'bun:test';
import type { Workflow } from '@waku/client';
import { definitionDraftKey, readDefinitionDraft } from './automation-editor';
import { comparison, draftSuggestion, durationLabel, insightsBasis, noSuggestion, stepOutcome } from './workflow-insights';

test('numbers read like the desktop says them', () => {
  expect([45, 89, 1_080, 3_600, 7_500].map(durationLabel)).toEqual(['45 s', '1 min', '18 min', '1 h', '2 h 5 min']);
  expect(insightsBasis({ runs: 1, sinceChange: false })).toBe('Your last 1 run');
  expect(insightsBasis({ runs: 4, sinceChange: true })).toBe('4 runs since your last change');
  expect(stepOutcome({ runs: 0, attempts: 0, failed: 0 })).toBe('Not reached yet');
  expect(stepOutcome({ runs: 3, attempts: 3, failed: 0 })).toBe('Always passed');
  expect(stepOutcome({ runs: 3, attempts: 5, failed: 2 })).toBe('Failed 2 of 5 times');
});

test('a change is judged against the runs before it', () => {
  expect(comparison({ now: null, before: null })).toBeNull();
  expect(comparison({ now: { clean: 1, runs: 3 }, before: null })?.better).toBeNull();
  expect(comparison({ now: { clean: 3, runs: 3 }, before: { clean: 1, runs: 3 } })?.better).toBe(true);
  expect(comparison({ now: { clean: 0, runs: 2 }, before: { clean: 1, runs: 3 } })?.better).toBe(false);
  expect(noSuggestion({ runs: 2, before: null, now: null })).toContain('once this has run 3 times');
  expect(noSuggestion({ runs: 9, before: { clean: 1, runs: 8 }, now: { clean: 1, runs: 1 } })).toContain('You changed');
  expect(noSuggestion({ runs: 9, before: null, now: { clean: 9, runs: 9 } })).toContain('running well');
});

test('a suggestion becomes an unsaved draft and never replaces other edits by itself', async () => {
  const id = '11111111-1111-4111-8111-111111111111';
  const workflow: Workflow = { id, projectId: id, name: 'Loop', prompt: '', limits: null, stages: [
    { title: 'Build', instructions: 'Build it', requiresDecision: false, teamId: null, action: { type: 'agent', agentId: id } }] };
  const items = new Map<string, string>();
  const storage = { getItem: async (key: string) => items.get(key) ?? null, setItem: async (key: string, value: string) => { items.set(key, value); }, removeItem: async (key: string) => { items.delete(key); } };
  const change = { step: 0, instructions: 'Build it, then run the tests' };
  expect(await draftSuggestion(storage as never, 'owner', workflow, 7, change, false)).toBe(true);
  const draft = readDefinitionDraft(items.get(definitionDraftKey('owner', id))!);
  expect(draft.revision).toBe(7);
  expect(draft.record.kind === 'workflow' && draft.record.stages[0]!.instructions).toBe(change.instructions);
  expect(draft.baseline?.kind === 'workflow' && draft.baseline.stages[0]!.instructions).toBe('Build it');
  // The draft now holds an edit, so a second suggestion has to ask.
  expect(await draftSuggestion(storage as never, 'owner', workflow, 7, { step: 0, instructions: 'Other' }, false)).toBe(false);
  expect(await draftSuggestion(storage as never, 'owner', workflow, 7, { step: 0, instructions: 'Other' }, true)).toBe(true);
});
