import { describe, expect, test } from 'bun:test';
import type { Agency, AgencyTask, Board, BoardTask, Product } from '@waku/client';

import { asks, crewInOrder, doing, money, nextStage, outside, progress } from './agency';

const task = (id: string, state: BoardTask['state'], owner = 'maker', extra: Partial<BoardTask> = {}): BoardTask => ({
  id, number: Number(id), projectId: 'p', goalId: null, parentId: null, title: `Task ${id}`, detail: '', state, owner,
  thread: null, note: null, revision: 1, createdAt: 0, updatedAt: 0, ...extra,
});
const entry = (taskId: string, extra: Partial<AgencyTask> = {}): AgencyTask => ({
  taskId, stage: 'idea', after: [], careful: false, plans: null, everyDays: null, rounds: 0, review: null, doneAt: null, ...extra,
});
const agency = (tasks: AgencyTask[], extra: Partial<Agency> = {}): Agency => ({
  projectId: 'p', idea: 'Maps', autonomy: 'everyStage', stage: 'idea', waiting: false, paused: false, teamId: 't', startedAt: 0, tasks,
  crew: [{ role: 'writer', agentId: 'writer', reportsTo: 'maker' }, { role: 'head', agentId: 'head', reportsTo: null }, { role: 'maker', agentId: 'maker', reportsTo: 'head' }],
  ...extra,
});
const board = (tasks: BoardTask[], pausedAgents: string[] = []): Board => ({ goals: [], tasks, pausedAgents, budgets: [], agencies: [] });

describe('agency on the phone', () => {
  test('asks a person only for what a lead cannot decide', () => {
    const tasks = [task('1', 'blocked'), task('2', 'review'), task('3', 'review', 'head'), task('4', 'backlog'), task('5', 'done')];
    const product = agency([entry('1'), entry('2'), entry('3'), entry('4', { careful: true, after: ['5'] }), entry('5')], { waiting: true });
    const kinds = (value: Agency) => asks(value, board(tasks)).map(ask => `${ask.kind}:${ask.id}`);
    expect(kinds(product)).toEqual(['unblock:1', 'allow:4', 'accept:3', 'openStage:stage:design']);
    expect(kinds({ ...product, waiting: false, autonomy: 'onlyCareful' })).toEqual(['unblock:1', 'allow:4']);
    expect(kinds({ ...product, waiting: false, paused: true, autonomy: 'everyTask' })).toEqual(['unblock:1', 'accept:2', 'accept:3']);
    // A public step whose turn has not come stays quiet.
    const early = agency([entry('4', { careful: true, stage: 'launch' })]);
    expect(asks(early, board(tasks))).toEqual([]);
  });

  test('says who does what', () => {
    const tasks = [task('1', 'working', 'maker', { thread: 'a' }), task('2', 'review', 'writer'), task('3', 'ready', 'writer')];
    const product = agency([entry('1'), entry('2')]);
    expect(doing(product, board(tasks), 'maker', () => false)).toMatchObject({ line: '#1 Task 1', busy: true, thread: 'a' });
    expect(doing(product, board(tasks), 'maker', () => true)).toMatchObject({ line: 'Has a question about #1', needsYou: true });
    expect(doing(product, board(tasks), 'writer', () => false).line).toBe('1 task waiting');
    expect(doing(product, board(tasks, ['writer']), 'writer', () => false).line).toBe('Paused');
    const reviewed = agency([entry('2', { review: 'look' })]);
    expect(doing(reviewed, board([tasks[1]!]), 'maker', () => false)).toMatchObject({ line: 'Reviewing #2 Task 2', thread: 'look' });
  });

  test('lists leads before their people and counts a stage', () => {
    expect(crewInOrder(agency([]))).toEqual([{ agentId: 'head', depth: 0 }, { agentId: 'maker', depth: 1 }, { agentId: 'writer', depth: 2 }]);
    expect(progress(agency([entry('1'), entry('2')]), board([task('1', 'done'), task('2', 'ready')]), 'idea')).toEqual({ done: 1, all: 2 });
    expect(nextStage('care')).toBeNull();
  });

  test('shows the product outside only when there is something to show', () => {
    const empty: Product = { settings: { site: null, words: [], appStore: null, github: null }, channels: [], posts: [], mentions: [], fresh: 0, site: null, revenue: null, revenueConnected: false, problems: [] };
    expect(outside(empty)).toEqual([]);
    expect(outside({ ...empty, fresh: 1, revenue: { currency: 'eur', last: 124_000, before: 0, payments: 3, asOf: 0 } }))
      .toEqual([['1,240 EUR', 'in the last 30 days'], ['1 new', 'comment or review']]);
    expect(money(-900, 'usd')).toBe('−9 USD');
    expect(money(1_200, 'jpy')).toBe('1,200 JPY');
  });
});
