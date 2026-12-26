import type { StepInsights, Workflow, WorkflowInsights } from '@waku/client';
import type { SubmissionStorage } from './automation-api';
import { cloneDefinition, definitionDraftKey, persistDefinitionDraft, readDefinitionDraft } from './automation-editor';

/** "45 s", "18 min", "2 h 5 min": as exact as a glance needs. */
export function durationLabel(seconds: number): string {
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} min`;
  const rest = minutes % 60;
  return rest ? `${Math.floor(minutes / 60)} h ${rest} min` : `${minutes / 60} h`;
}

/** Which runs the numbers are about. */
export function insightsBasis(insights: Pick<WorkflowInsights, 'runs' | 'sinceChange'>): string {
  const runs = insights.runs === 1 ? '1 run' : `${insights.runs} runs`;
  return insights.sinceChange ? `${runs} since your last change` : `Your last ${runs}`;
}

/** What happened at a step, in words that need no legend. */
export function stepOutcome({ attempts, failed, runs }: Pick<StepInsights, 'attempts' | 'failed' | 'runs'>): string {
  if (!attempts) return 'Not reached yet';
  if (failed) return `Failed ${failed} of ${attempts} times`;
  return attempts === runs ? 'Always passed' : `Ran ${attempts} times, never failed`;
}

const MINIMUM_RUNS = 3;
/** Why there is no suggestion, when there is none. */
export function noSuggestion(insights: Pick<WorkflowInsights, 'runs' | 'before' | 'now'>): string {
  if (insights.before && (insights.now?.runs ?? 0) < MINIMUM_RUNS) {
    return `You changed this workflow. Ion looks for the next improvement after ${MINIMUM_RUNS} finished runs.`;
  }
  return insights.runs < MINIMUM_RUNS
    ? `Ion suggests an improvement once this has run ${MINIMUM_RUNS} times.`
    : 'Nothing stands out. This workflow is running well.';
}

/** Whether the last change helped, in runs that got through without a failure. */
export function comparison(insights: Pick<WorkflowInsights, 'before' | 'now'>): { text: string; better: boolean | null } | null {
  const { before, now } = insights;
  if (!now) return null;
  if (!before) return { text: `${now.clean} of ${now.runs} runs had no failed step.`, better: null };
  const was = before.clean / Math.max(1, before.runs), is = now.clean / Math.max(1, now.runs);
  return {
    text: `Since your last change, ${now.clean} of ${now.runs} runs had no failed step. Before it, ${before.clean} of ${before.runs}.`,
    better: is === was ? null : is > was,
  };
}

/** Puts the suggested edit in the phone's draft of this workflow, so the editor
 * opens with it and nothing is saved until the user saves. Answers false when a
 * draft with other edits is already there and `replace` was not chosen. */
export async function draftSuggestion(storage: SubmissionStorage, owner: string, workflow: Workflow, revision: number,
  suggestion: { step: number; instructions: string | null }, replace: boolean): Promise<boolean> {
  const key = definitionDraftKey(owner, workflow.id);
  const baseline = cloneDefinition({ ...workflow, kind: 'workflow' });
  if (!replace) {
    const saved = await storage.getItem(key);
    if (saved) {
      let untouched = false;
      try { const draft = readDefinitionDraft(saved); untouched = JSON.stringify(draft.record) === JSON.stringify(draft.baseline); } catch { /* Kept for the user to look at. */ }
      if (!untouched) return false;
    }
  }
  const stages = workflow.stages.map((stage, index) => index === suggestion.step && suggestion.instructions !== null
    ? { ...stage, instructions: suggestion.instructions } : stage);
  await persistDefinitionDraft(storage, key, { version: 1, revision, baseline, record: { ...workflow, stages, kind: 'workflow' } });
  return true;
}
