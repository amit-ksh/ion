import type { AgentProfile, Command, Product } from '@waku/client';
import { router } from 'expo-router';
import { useRef, useState } from 'react';
import { ActivityIndicator, RefreshControl, ScrollView, StyleSheet, Text, TextInput, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { AgentAvatar } from '@/components/agent-avatar';
import { ApprovalCard } from '@/components/approval-card';
import { Chip } from '@/components/chip';
import { ConnectionBanner } from '@/components/connection-banner';
import { EntityRow, rowPosition } from '@/components/entity-row';
import { useScreenHeaderInset } from '@/components/screen-header';
import { WorkbenchButton, WorkbenchState } from '@/components/workbench';
import { Radius, Type } from '@/constants/theme';
import { useAutomationQuery } from '@/hooks/use-automation-query';
import { useTaskState } from '@/hooks/use-daemon-data';
import { useTheme } from '@/hooks/use-theme';
import { asks, crewInOrder, doing, outside, progress, STAGES, stageName, type Ask } from '@/lib/agency';
import { useRuntime } from '@/lib/runtime-context';

/** One product: how far it is, what waits for you, and who does what. */
export default function AgencyScreen() {
  const theme = useTheme();
  const insets = useSafeAreaInsets();
  const header = useScreenHeaderInset();
  const runtime = useRuntime();
  const tasks = useTaskState();
  const [chosen, setChosen] = useState<string | null>(null);
  const [answering, setAnswering] = useState<string | null>(null);
  const [answer, setAnswer] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const locked = useRef(false);
  const state = useAutomationQuery(['agency', chosen], async client => {
    const [found, control] = await Promise.all([client.request({ type: 'loadBoard', projectId: null }), client.request({ type: 'loadWorkspaceControl' })]);
    if (found.type !== 'board' || control.type !== 'workspaceControl') throw new Error('Could not load the agency. Pull to refresh.');
    const agency = found.board.agencies.find(other => other.projectId === chosen) ?? found.board.agencies.at(-1) ?? null;
    let product: Product | null = null;
    if (agency) {
      // Numbers are an extra; without them the rest still helps.
      const reply = await client.request({ type: 'outreach', projectId: agency.projectId, request: { type: 'load' } }).catch(() => null);
      if (reply?.type === 'outreach') product = reply.reply.product;
    }
    const agents = new Map(control.snapshot.records.filter((r): r is AgentProfile & { kind: 'agent' } => r.kind === 'agent').map(agent => [agent.id, agent]));
    return { board: found.board, agency, agents, product };
  });
  const { data, query, daemon } = state;
  const agency = data?.agency;
  const name = (id: string) => tasks.data?.projects.find(project => project.id === id)?.name ?? 'Product';

  async function send(command: Command) {
    const client = daemon.client;
    if (!client || !state.fresh || locked.current) return;
    locked.current = true; setBusy(true); setProblem(null);
    try { await client.request(command); setAnswering(null); setAnswer(''); }
    catch (cause) { setProblem(cause instanceof Error ? cause.message : String(cause)); }
    finally { locked.current = false; setBusy(false); void query.refetch(); }
  }
  const disabled = busy || !state.fresh;

  function card(ask: Ask) {
    if (ask.kind === 'openStage') {
      return <ApprovalCard key={ask.id} kind="Next stage" icon={{ ios: 'flag', android: 'flag', web: 'flag' }} title={`Go on to ${stageName(ask.stage)}`}
        detail="Everything in this stage is done." approve={{ label: 'Go on', disabled, onPress: () => void send({ type: 'openNextStage', projectId: agency!.projectId }) }} />;
    }
    const { task } = ask;
    const move = (to: 'ready' | 'done', message: string | null) =>
      void send({ type: 'moveBoardTask', id: task.id, expectedRevision: task.revision, state: to, message });
    const words = ask.kind === 'allow' ? { kind: 'Your yes', label: 'Start', icon: { ios: 'hand.raised', android: 'front_hand', web: 'front_hand' } as const }
      : ask.kind === 'accept' ? { kind: 'Result', label: 'Accept', icon: { ios: 'checkmark.seal', android: 'task_alt', web: 'task_alt' } as const }
        : { kind: 'Stuck', label: 'Answer', icon: { ios: 'exclamationmark.triangle', android: 'warning', web: 'warning' } as const };
    const reply = () => { setAnswering(answering === task.id ? null : task.id); setAnswer(''); };
    return <View key={ask.id} style={styles.ask}>
      <ApprovalCard kind={words.kind} icon={words.icon} title={task.title} requester={{ name: data?.agents.get(task.owner ?? '')?.name ?? 'Your crew' }}
        detail={task.note ?? (ask.kind === 'allow' ? 'This becomes public, costs money or is hard to undo.' : null)}
        open={task.thread ? () => router.push({ pathname: '/session/[id]', params: { id: task.thread! } }) : null}
        approve={{ label: words.label, disabled, onPress: ask.kind === 'unblock' ? reply : () => move(ask.kind === 'allow' ? 'ready' : 'done', null) }}
        reject={ask.kind === 'accept' ? { label: 'Send back', disabled, onPress: reply } : null} />
      {answering === task.id && <View style={styles.answer}>
        <TextInput multiline autoFocus value={answer} onChangeText={setAnswer} accessibilityLabel="Your answer"
          placeholder={ask.kind === 'accept' ? 'What should change?' : 'Your answer. They go on with it right away'} placeholderTextColor={theme.textTertiary}
          style={[styles.input, { backgroundColor: theme.surfaceMuted, borderColor: theme.borderStrong, color: theme.text }]} />
        <WorkbenchButton label="Send" primary disabled={disabled || !answer.trim()} onPress={() => move('ready', answer.trim())} />
      </View>}
    </View>;
  }

  const waiting = agency && data ? asks(agency, data.board) : [];
  const crew = agency ? crewInOrder(agency) : [];
  const figures = data?.product ? outside(data.product) : [];
  return <ScrollView style={{ backgroundColor: theme.background }} keyboardShouldPersistTaps="handled"
    contentContainerStyle={[styles.content, { paddingTop: header + 8, paddingBottom: insets.bottom + 24 }]}
    refreshControl={<RefreshControl refreshing={query.isFetching && Boolean(data)} onRefresh={() => void query.refetch()} tintColor={theme.textSecondary} />}>
    <ConnectionBanner />
    {(problem ?? query.error?.message) && <Text accessibilityRole="alert" style={[styles.body, { color: theme.danger }]}>{problem ?? query.error?.message}</Text>}
    {!agency ? (query.error ? null : daemon.phase !== 'connected'
      ? <WorkbenchState icon={{ android: 'link_off', web: 'link_off' }} title="Connect to your computer" detail="Your agency works there." />
      : !data ? <ActivityIndicator accessibilityLabel="Loading the agency" color={theme.accent} style={styles.loading} />
        : <WorkbenchState icon={{ android: 'groups', web: 'groups' }} title="No product yet" detail="Start one on your computer, under Agency. Then you can follow it and answer your crew here." />)
      : <>
        {data.board.agencies.length > 1 && <View style={styles.chips}>
          {data.board.agencies.map(other => <Chip key={other.projectId} label={name(other.projectId)} chevron={false} active={other.projectId === agency.projectId} onPress={() => setChosen(other.projectId)} />)}
        </View>}
        <View style={styles.head}>
          <Text accessibilityRole="header" style={[styles.name, { color: theme.text }]}>{name(agency.projectId)}</Text>
          <Text numberOfLines={3} style={[styles.body, { color: theme.textSecondary }]}>{agency.idea}</Text>
        </View>
        <View style={styles.stages}>
          {STAGES.map(stage => {
            const { done, all } = progress(agency, data.board, stage);
            const [at, now] = [STAGES.indexOf(stage), STAGES.indexOf(agency.stage)];
            const share = at < now ? 1 : all && at === now ? done / all : 0;
            return <View key={stage} accessible accessibilityLabel={`${stageName(stage)}: ${at < now ? 'done' : at > now ? 'later' : `${done} of ${all}`}`} style={styles.stage}>
              <View style={[styles.track, { backgroundColor: theme.overlayStrong }]}><View style={{ backgroundColor: at < now ? theme.success : theme.accent, height: 4, width: `${Math.round(share * 100)}%` }} /></View>
              <Text numberOfLines={1} style={[styles.small, { color: at === now ? theme.text : theme.textTertiary, fontWeight: at === now ? '600' : '400' }]}>{stageName(stage)}</Text>
            </View>;
          })}
        </View>
        {waiting.length > 0 && <><Heading text="For you" />{waiting.map(card)}</>}
        {figures.length > 0 && <View style={styles.figures}>
          {figures.map(([value, label]) => <View key={label} accessible accessibilityLabel={`${value}, ${label}`} style={[styles.figure, { backgroundColor: theme.ticket, borderColor: theme.ticketBorder }]}>
            <Text style={[styles.value, { color: theme.text }]}>{value}</Text>
            <Text style={[styles.small, { color: theme.textTertiary }]}>{label}</Text>
          </View>)}
        </View>}
        <Heading text="Who is on it" />
        <View>
          {crew.map(({ agentId, depth }, index) => {
            const agent = data.agents.get(agentId);
            const now = doing(agency, data.board, agentId, thread => Boolean(runtime.permissions[thread] || runtime.userInputs[thread]));
            return <EntityRow key={agentId} position={rowPosition(index, crew.length)} title={agent?.name ?? 'Removed'} subtitle={now.line}
              leading={<View style={{ marginLeft: Math.min(depth, 3) * 16 }}><AgentAvatar provider={agent?.provider} size={32} presence={now.needsYou ? 'needsYou' : now.busy ? 'working' : 'idle'} /></View>}
              accessibilityHint={now.thread ? 'Opens what they are doing' : 'Opens this agent'}
              onPress={() => router.push(now.thread ? { pathname: '/session/[id]', params: { id: now.thread } } : { pathname: '/agent-editor', params: { id: agentId } })} />;
          })}
        </View>
        <WorkbenchButton label={agency.paused ? 'Go on' : 'Pause'} disabled={disabled} onPress={() => void send({ type: 'pauseAgency', projectId: agency.projectId, paused: !agency.paused })} />
      </>}
  </ScrollView>;
}

function Heading({ text }: { text: string }) {
  const theme = useTheme();
  return <Text accessibilityRole="header" style={[styles.heading, { color: theme.text }]}>{text}</Text>;
}

const styles = StyleSheet.create({
  content: { alignSelf: 'center', gap: 16, maxWidth: 1000, paddingHorizontal: 16, width: '100%' },
  loading: { padding: 32 },
  chips: { flexDirection: 'row', flexWrap: 'wrap', gap: 8 },
  head: { gap: 6 },
  name: { ...Type.page, fontWeight: '600' },
  body: { ...Type.body },
  small: { ...Type.meta, fontVariant: ['tabular-nums'] },
  stages: { flexDirection: 'row', gap: 6 },
  stage: { flex: 1, gap: 5, minWidth: 0 },
  track: { borderRadius: Radius.pill, height: 4, overflow: 'hidden' },
  heading: { ...Type.title, fontWeight: '600', marginBottom: -6 },
  ask: { gap: 8 },
  answer: { gap: 8 },
  input: { ...Type.body, borderRadius: Radius.medium, borderWidth: StyleSheet.hairlineWidth, minHeight: 88, padding: 12, textAlignVertical: 'top' },
  figures: { flexDirection: 'row', flexWrap: 'wrap', gap: 10 },
  figure: { borderRadius: Radius.large, borderWidth: StyleSheet.hairlineWidth, flexBasis: '46%', flexGrow: 1, gap: 2, padding: 14 },
  value: { ...Type.title, fontWeight: '600' },
});
