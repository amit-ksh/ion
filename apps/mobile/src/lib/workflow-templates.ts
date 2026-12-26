import type { ProviderKind, WakuClient, Workflow } from '@waku/client';

/** The ready-made loops that ship with Ion, in the desktop's order. The daemon
 * owns their steps; a test keeps these names in line with its files. */
export const WORKFLOW_TEMPLATES: readonly { name: string; about: string }[] = [
  { name: 'Build a feature', about: 'Build, check and review until the tests pass.' },
  { name: 'Fix a bug', about: 'Reproduce it with a failing test first, then fix it.' },
  { name: 'Review and improve', about: 'Review the current branch and fix what the review finds.' },
  { name: 'Strengthen the tests', about: 'Find untested behaviour and cover it.' },
  { name: 'Design a screen', about: 'Design, build and critique until it holds up.' },
  { name: 'Improve a model or prompt', about: 'Change one thing, measure it, and keep what helps.' },
  { name: 'Make a video or audio piece', about: 'Script it, render it, and check the result.' },
  { name: 'Research a question', about: 'Collect sources, write it up, and check every claim.' },
];

/** Opens a ready-made loop as an unsaved workflow. The computer first saves the
 * agents it names that do not exist yet, on this harness. */
export async function openWorkflowTemplate(client: Pick<WakuClient, 'request'>, projectId: string, name: string, provider: ProviderKind): Promise<{ workflow: Workflow; revision: number }> {
  const response = await client.request({ type: 'openWorkflow', projectId, origin: { type: 'template', name }, provider, accountId: null, model: null });
  if (response.type !== 'workflowOpened') throw new Error('Could not open this workflow. Refresh to retry.');
  return { workflow: response.workflow, revision: response.snapshot.revision };
}
