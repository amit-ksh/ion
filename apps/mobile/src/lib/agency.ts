import type { Agency, Board, BoardTask, Product, Stage } from '@waku/client';

/** The same rules as the desktop's Agency page (`agency_ui.rs`). */
export const STAGES: Stage[] = ['idea', 'design', 'build', 'check', 'launch', 'grow', 'care'];

export function stageName(stage: Stage): string {
  return stage[0]!.toUpperCase() + stage.slice(1);
}
export function nextStage(stage: Stage): Stage | null {
  return STAGES[STAGES.indexOf(stage) + 1] ?? null;
}

const closed = (task: BoardTask) => task.state === 'done' || task.state === 'canceled';
function leadOf(agency: Agency, agent: string | null): string | null {
  return agency.crew.find(member => member.agentId === agent)?.reportsTo ?? null;
}
function find(board: Board, id: string): BoardTask | undefined {
  return board.tasks.find(task => task.id === id);
}

/** Closed tasks out of all of them. */
export function progress(agency: Agency, board: Board, stage: Stage): { done: number; all: number } {
  const tasks = agency.tasks.filter(entry => entry.stage === stage).flatMap(entry => find(board, entry.taskId) ?? []);
  return { done: tasks.filter(closed).length, all: tasks.length };
}

/** Something only a person can decide. */
export type Ask =
  | { kind: 'openStage'; id: string; stage: Stage }
  | { kind: 'allow' | 'accept' | 'unblock'; id: string; task: BoardTask };

export function asks(agency: Agency, board: Board): Ask[] {
  const entries = agency.tasks.flatMap(entry => {
    const task = find(board, entry.taskId);
    return task ? [{ entry, task }] : [];
  });
  const found: Ask[] = entries.filter(({ task }) => task.state === 'blocked')
    .map(({ task }) => ({ kind: 'unblock', id: task.id, task }));
  if (!agency.paused) {
    for (const { entry, task } of entries) {
      const ready = entry.after.every(id => { const before = find(board, id); return !before || closed(before); });
      if (entry.careful && task.state === 'backlog' && ready && STAGES.indexOf(entry.stage) <= STAGES.indexOf(agency.stage)) {
        found.push({ kind: 'allow', id: task.id, task });
      }
    }
  }
  for (const { entry, task } of entries) {
    if (task.state !== 'review') continue;
    const unled = leadOf(agency, task.owner) === null && agency.autonomy !== 'onlyCareful';
    if (entry.careful || agency.autonomy === 'everyTask' || unled) found.push({ kind: 'accept', id: task.id, task });
  }
  const next = agency.waiting ? nextStage(agency.stage) : null;
  if (next) found.push({ kind: 'openStage', id: `stage:${next}`, stage: next });
  return found;
}

/** What one member of the crew does now, and the conversation it happens in. */
export function doing(agency: Agency, board: Board, agent: string, waits: (thread: string) => boolean): {
  line: string; busy: boolean; needsYou: boolean; thread: string | null;
} {
  const rest = { busy: false, needsYou: false, thread: null };
  for (const entry of agency.tasks) {
    const task = entry.review ? find(board, entry.taskId) : undefined;
    if (task && leadOf(agency, task.owner) === agent) {
      return { line: `Reviewing #${task.number} ${task.title}`, busy: true, needsYou: false, thread: entry.review };
    }
  }
  const mine = board.tasks.filter(task => task.projectId === agency.projectId && task.owner === agent);
  const working = mine.find(task => task.state === 'working');
  if (working) {
    const asking = working.thread !== null && waits(working.thread);
    return {
      line: asking ? `Has a question about #${working.number}` : `#${working.number} ${working.title}`,
      busy: true, needsYou: asking, thread: working.thread,
    };
  }
  if (agency.paused || board.pausedAgents.includes(agent)) return { ...rest, line: 'Paused' };
  const stuck = mine.find(task => task.state === 'blocked');
  if (stuck) return { line: `Stuck on #${stuck.number} ${stuck.title}`, busy: false, needsYou: true, thread: stuck.thread };
  const waiting = mine.filter(task => task.state === 'ready').length;
  return { ...rest, line: waiting === 0 ? 'Free' : waiting === 1 ? '1 task waiting' : `${waiting} tasks waiting` };
}

/** Each lead followed by the people who report to it. */
export function crewInOrder(agency: Agency): { agentId: string; depth: number }[] {
  const ordered: { agentId: string; depth: number }[] = [];
  const visit = (agentId: string, depth: number) => {
    if (depth > 8 || ordered.some(member => member.agentId === agentId)) return;
    ordered.push({ agentId, depth });
    for (const member of agency.crew) if (member.reportsTo === agentId) visit(member.agentId, depth + 1);
  };
  for (const member of agency.crew) if (member.reportsTo === null) visit(member.agentId, 0);
  return ordered;
}

const WHOLE = new Set(['jpy', 'krw', 'vnd', 'clp']);
export function money(amount: number, currency: string): string {
  const value = Math.trunc(Math.abs(WHOLE.has(currency) ? amount : amount / 100));
  return `${amount < 0 ? '−' : ''}${String(value).replace(/\B(?=(\d{3})+$)/g, ',')} ${currency.toUpperCase()}`;
}
/** A few words about the product outside its project; empty before launch. */
export function outside(product: Product): [string, string][] {
  const drafts = product.posts.filter(post => post.to.some(channel => !post.sent.some(sent => sent.channel === channel))).length;
  return [
    ...(product.site ? [[product.site.up ? 'Up' : 'Down', product.site.up ? `answers in ${product.site.millis} ms` : product.site.detail ?? 'does not answer'] as [string, string]] : []),
    ...(product.revenue ? [[money(product.revenue.last, product.revenue.currency), 'in the last 30 days'] as [string, string]] : []),
    ...(product.fresh ? [[`${product.fresh} new`, product.fresh === 1 ? 'comment or review' : 'comments and reviews'] as [string, string]] : []),
    ...(drafts ? [[String(drafts), drafts === 1 ? 'post to publish on the desktop' : 'posts to publish on the desktop'] as [string, string]] : []),
  ];
}
