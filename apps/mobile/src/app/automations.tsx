import AsyncStorage from '@react-native-async-storage/async-storage';
import type { AutomationRun, Routine, Workflow, WorkflowStage } from '@waku/client';
import * as Crypto from 'expo-crypto';
import { Stack, router } from 'expo-router';
import { useEffect, useMemo, useRef, useState } from 'react';
import { ActivityIndicator, FlatList, Pressable, RefreshControl, StyleSheet, Switch, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { AppSymbol } from '@/components/app-symbol';
import { AutomationButton } from '@/components/automation-controls';
import { ArtifactFilter } from '@/components/artifact-filter';
import { EntityRow, rowPosition } from '@/components/entity-row';
import { Sheet, SheetRow } from '@/components/sheet';
import { OverflowMenu } from '@/components/overflow-menu';
import { RunStatusIcon, StageProgress, runStatus } from '@/components/run-row';
import { SegmentedTabs } from '@/components/segmented-tabs';
import { StatusText } from '@/components/ticket-card';
import { WorkbenchButton, WorkbenchState } from '@/components/workbench';
import { ConnectionBanner } from '@/components/connection-banner';
import { HeaderAction, nativeHeaderButtons, useScreenHeaderInset } from '@/components/screen-header';
import { useAutomationQuery } from '@/hooks/use-automation-query';
import { useTaskState } from '@/hooks/use-daemon-data';
import { useTheme } from '@/hooks/use-theme';
import { automationStatus, scheduleLabel, stageWorker, workflowTransition, startSavedAutomation, requestMobileAutomation } from '@/lib/automation-api';
import { WORKFLOW_TEMPLATES } from '@/lib/workflow-templates';
import { localTimeLabel, relativeTimeLabel } from '@/lib/time-labels';
import { MonoFont, Type } from '@/constants/theme';

type Tab = 'Workflows' | 'Routines' | 'Runs';
type Definition = (Workflow & { kind: 'workflow' }) | (Routine & { kind: 'routine' });
export default function AutomationsScreen() {
  const theme = useTheme();
  const headerInset = useScreenHeaderInset();
  const insets = useSafeAreaInsets();
  const taskState = useTaskState();
  const [tab, setTab] = useState<Tab>('Workflows');
  const [project, setProject] = useState<string | null>(null);
  const [after, setAfter] = useState<string | null>(null);
  const [previous, setPrevious] = useState<(string | null)[]>([]);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const locked = useRef(false);
  const state = useAutomationQuery(['list', project, after], async (client) => {
    const [definitions, history] = await Promise.all([
      client.request({ type: 'loadWorkspaceControl' }),
      client.request({ type: 'listAutomationRuns', pendingOnly: false, projectId: project, definitionId: null, after, limit: 32 }),
    ]);
    if (definitions.type !== 'workspaceControl' || history.type !== 'automationRuns') throw new Error('Unexpected automation collection. Refresh to retry.');
    return { snapshot: definitions.snapshot, history: history.page };
  });
  const { data, daemon, fresh, query } = state;
  const scope = `${daemon.activeProfile?.id}:${daemon.activeProfile?.address}`;
  const scopeRef = useRef(scope); scopeRef.current = scope;
  const mounted = useRef(true);
  const visible = useRef(state.visible); visible.current = state.visible;
  useEffect(() => () => { mounted.current = false; }, []);
  useEffect(() => { setProject(null); setAfter(null); setPrevious([]); setExpanded(null); setMessage(null); }, [scope]);
  const definitions = useMemo(() => data?.snapshot.records.filter((r): r is Definition =>
    (r.kind === 'workflow' || r.kind === 'routine') && (!project || r.projectId === project)) ?? [], [data?.snapshot, project]);
  const names = useMemo(() => new Map(taskState.data?.projects.map((p) => [p.id, p.name]) ?? []), [taskState.data]);
  const teamNames = useMemo(() => new Map(data?.snapshot.records.filter((r) => r.kind === 'team').map((r) => [r.id, r.name]) ?? []), [data?.snapshot]);
  const agentNames = useMemo(() => new Map(data?.snapshot.records.filter((r) => r.kind === 'agent').map((r) => [r.id, r.name]) ?? []), [data?.snapshot]);
  const rows: (Definition | AutomationRun)[] = tab === 'Runs' ? data?.history.runs ?? [] : definitions.filter((r) => r.kind === (tab === 'Workflows' ? 'workflow' : 'routine'));

  async function action(id: string, operation: () => Promise<void>) {
    if (!fresh || !daemon.client || locked.current) return;
    const startedScope = scope;
    locked.current = true; setBusy(id); setMessage(null);
    try { await operation(); if (scopeRef.current === startedScope) await query.refetch(); }
    catch (cause) { if (scopeRef.current === startedScope) setMessage(cause instanceof Error ? cause.message : String(cause)); }
    finally { locked.current = false; setBusy(null); }
  }
  function run(definition: Definition) {
    const client = daemon.client;
    if (!client || !data) return;
    void action(definition.id, async () => {
      const result = await startSavedAutomation(client, AsyncStorage, scope, definition.id, data.snapshot.revision, Crypto.randomUUID);
      if (mounted.current && visible.current && scopeRef.current === scope) router.push({ pathname: '/automation/[id]', params: { id: result.id } });
    });
  }
  function pause(routine: Routine) {
    const client = daemon.client;
    if (!client || !data) return;
    void action(routine.id, async () => {
      const response = await requestMobileAutomation(client, { type: 'setRoutinePaused', id: routine.id, expectedRevision: data.snapshot.revision, paused: !routine.paused });
      if (response.type !== 'workspaceControl') throw new Error('Unexpected schedule response. Refresh before retrying.');
    });
  }
  function changeProject(id: string | null) { setProject(id); setAfter(null); setPrevious([]); setExpanded(null); }

  const runs = data?.history.runs ?? [];
  const lastRuns = new Map<string, AutomationRun>();
  for (const item of runs) {
    const key = item.routineId ?? item.workflowId;
    if (key && !lastRuns.has(key)) lastRuns.set(key, item);
  }
  const disabled = !fresh || busy !== null;
  const create = (params: { kind: 'workflow' | 'routine'; template?: string }) => router.push({ pathname: '/automation-editor', params: { ...params, ...(project ? { projectId: project } : {}) } });
  const start = (template?: string) => { setStarting(false); create({ kind: 'workflow', ...(template ? { template } : {}) }); };
  const addAction = tab === 'Runs' ? null : {
    icon: { ios: 'plus', android: 'add', web: 'add' } as const,
    label: tab === 'Workflows' ? 'New workflow' : 'New routine',
    onPress: () => tab === 'Workflows' ? setStarting(true) : create({ kind: 'routine' }),
  };
  const agentName = (id: string) => agentNames.get(id) ?? 'an unavailable agent';
  /** Who or what does a step, in a few words. */
  function worker(stage: WorkflowStage): string {
    if (stage.action?.type === 'agent') return agentName(stage.action.agentId);
    if (stage.action?.type === 'together') return `${stage.action.branches.map(branch => agentName(branch.agentId)).join(' + ')}, side by side`;
    if (stage.action?.type === 'check') return stageWorker(stage.action) ?? 'Commands';
    return stage.teamId ? teamNames.get(stage.teamId) ?? 'Team' : 'Nobody yet';
  }
  return <View style={[styles.screen, { backgroundColor: theme.background }]}>
    <Stack.Screen options={{
      headerRight: addAction ? () => <HeaderAction {...addAction} /> : undefined,
      unstable_headerRightItems: addAction ? () => nativeHeaderButtons([addAction]) : undefined,
    }} />
    <FlatList data={rows} keyExtractor={(row) => row.id} contentContainerStyle={[styles.content, { paddingTop: headerInset + 8, paddingBottom: insets.bottom + 24 }]}
      refreshControl={<RefreshControl refreshing={query.isFetching} onRefresh={() => void query.refetch()} tintColor={theme.textSecondary} />}
      ListHeaderComponent={<View style={styles.header}>
        <ConnectionBanner />
        <SegmentedTabs tabs={TABS} value={tab} onChange={(value) => { setTab(value); setExpanded(null); }} />
        <View style={styles.toolbar}>
          <ArtifactFilter label="Projects" value={project} choices={taskState.data?.projects ?? []} disabled={!taskState.data} onChange={changeProject} />
          {busy && <ActivityIndicator color={theme.accent} accessibilityLabel="Updating" />}
        </View>
        {!fresh && data && <Text style={[styles.body, { color: theme.textSecondary }]}>Saved status · refresh to use controls</Text>}
        {(message || query.error) && <Text accessibilityRole="alert" style={[styles.body, { color: theme.danger }]}>{message ?? query.error?.message}</Text>}
      </View>}
      ListEmptyComponent={query.isPending && query.isFetching ? <ActivityIndicator accessibilityLabel="Loading automations" color={theme.accent} style={styles.loading} />
        : <WorkbenchState icon={tab === 'Runs' ? { android: 'history', web: 'history' } : tab === 'Workflows' ? { android: 'account_tree', web: 'account_tree' } : { android: 'schedule', web: 'schedule' }}
          title={tab === 'Runs' ? 'No runs yet' : `No ${tab === 'Workflows' ? 'workflows' : 'routines'} yet`}
          detail={tab === 'Runs' ? 'Runs appear here when a workflow or routine starts.' : tab === 'Workflows' ? 'Save the steps you repeat, such as build, check, review, and run them with one tap.' : 'Give an agent a job to do on a schedule.'} />}
      renderItem={({ item, index }) => {
        const position = rowPosition(index, rows.length);
        if (!('kind' in item)) return <EntityRow position={position}
          leading={<RunStatusIcon status={item.status} />}
          title={item.name}
          subtitle={`${names.get(item.projectId) ?? 'Project'} · ${relativeTimeLabel(item.createdAt)}`}
          accessibilityLabel={`Open ${item.name}, ${automationStatus(item.status)}`}
          trailing={<StatusText {...runStatus(item.status)} />}
          onPress={() => router.push({ pathname: '/automation/[id]', params: { id: item.id } })}
          footer={<>
            <StageProgress run={item} />
            {item.reason && <Text numberOfLines={2} style={[styles.small, { color: theme.textSecondary }]}>{item.reason}</Text>}
          </>} />;
        const routine = item.kind === 'routine' ? item : null;
        const last = lastRuns.get(item.id);
        const stageCount = item.kind === 'workflow' ? item.stages.length : 0;
        const schedule = routine
          ? `${scheduleLabel(routine.intervalMinutes, routine.calendar)} · ${routine.paused ? 'Paused' : `Next ${localTimeLabel(routine.nextRun)}`}`
          : `${stageCount} ${stageCount === 1 ? 'step' : 'steps'}`;
        const lastRun = last ? `Last run ${automationStatus(last.status).toLowerCase()} ${relativeTimeLabel(last.createdAt)}` : 'No runs yet';
        const open = expanded === item.id;
        return <EntityRow position={position}
          leading={<AppSymbol name={routine ? { android: 'schedule', web: 'schedule' } : { android: 'account_tree', web: 'account_tree' }} size={20} tintColor={theme.textTertiary} />}
          title={item.name}
          subtitle={`${names.get(item.projectId) ?? 'Project'} · ${schedule}`}
          subtitleLines={2}
          meta={last ? lastRun : null}
          accessibilityLabel={`${open ? 'Hide' : 'Show'} ${item.name} steps`}
          accessibilityHint={`${schedule}. ${lastRun}`}
          onPress={() => setExpanded(open ? null : item.id)}
          trailing={<>
            <Pressable accessibilityRole="button" accessibilityLabel={`Run ${item.name} now`} accessibilityState={{ disabled, busy: busy === item.id }} disabled={disabled} onPress={() => run(item)}
              style={({ pressed }) => [styles.run, { opacity: disabled ? 0.4 : pressed ? 0.5 : 1 }]}>
              <AppSymbol name={{ ios: 'play.fill', android: 'play_arrow', web: 'play_arrow' }} size={24} tintColor={theme.accent} />
            </Pressable>
            <OverflowMenu label={`More actions for ${item.name}`} disabled={disabled}
              actions={[...(routine ? [] : [{ id: 'insights', title: 'Insights', image: 'chart.bar' as const }]), { id: 'edit', title: 'Edit', image: 'pencil' }, { id: 'instructions', title: open ? 'Hide details' : 'Show details', image: 'doc.text' },
                ...(routine ? [{ id: 'toggle', title: routine.paused ? 'Turn on schedule' : 'Pause schedule' }] : [])]}
              onAction={(id) => {
                if (id === 'insights') router.push({ pathname: '/workflow-insights/[id]', params: { id: item.id } });
                else if (id === 'edit') router.push({ pathname: '/automation-editor', params: { id: item.id, kind: item.kind } });
                else if (id === 'instructions') setExpanded(open ? null : item.id);
                else if (id === 'toggle' && routine) pause(routine);
              }} />
          </>}
          footer={open || routine?.lastError ? <>
            {routine?.lastError && <Text style={[styles.small, { color: theme.danger }]}>{routine.lastError}</Text>}
            {open && <View style={[styles.instructions, { borderColor: theme.border }]}>
              <Text selectable style={[styles.body, { color: theme.textSecondary }]}>{item.kind === 'workflow' ? item.prompt : item.instructions}</Text>
              {item.kind === 'workflow' && item.stages.map((s, stage) => {
                const notes = [
                  s.requiresDecision ? 'Asks you before it starts' : null,
                  routeNote(s.transition, stage),
                  s.requiredFormats?.length ? `Must produce ${s.requiredFormats.join(', ').toUpperCase()}` : null,
                ].filter(Boolean);
                return <View key={stage} style={styles.stage}>
                  <Text style={[styles.stageNumber, { color: theme.textTertiary }]}>{stage + 1}</Text>
                  <View style={styles.stageCopy}>
                    <Text style={[styles.body, { color: theme.text, fontWeight: '500' }]}>{s.title}</Text>
                    <Text style={[styles.small, s.action?.type === 'check' && { fontFamily: MonoFont }, { color: theme.textSecondary }]}>{worker(s)}</Text>
                    {notes.map((note) => <Text key={note} style={[styles.small, { color: theme.textTertiary }]}>{note}</Text>)}
                  </View>
                </View>;
              })}
            </View>}
            {!routine && open && last && <WorkbenchButton label="Insights" icon={{ android: 'bar_chart', web: 'bar_chart' }} onPress={() => router.push({ pathname: '/workflow-insights/[id]', params: { id: item.id } })} />}
            {routine && open && <View style={styles.toggle}>
              <Text style={[styles.body, styles.grow, { color: theme.text }]}>Run on schedule</Text>
              <Switch accessibilityLabel={routine.paused ? `Turn on ${routine.name}` : `Pause ${routine.name}`} value={!routine.paused} disabled={disabled}
                onValueChange={() => pause(routine)} trackColor={{ false: theme.overlayStrong, true: theme.primary }}
                thumbColor={routine.paused ? theme.textTertiary : theme.onPrimary} />
            </View>}
          </> : null} />;
      }}
      ListFooterComponent={tab === 'Runs' ? <View style={styles.toolbar}>
        {previous.length > 0 && <AutomationButton label="Previous runs" disabled={disabled} onPress={() => { const older = [...previous]; setAfter(older.pop() ?? null); setPrevious(older); }} />}
        {data?.history.nextCursor && <AutomationButton label="Next runs" disabled={disabled} onPress={() => { setPrevious([...previous, after]); setAfter(data.history.nextCursor); }} />}
      </View> : null} />
    <Sheet visible={starting} onDismiss={() => setStarting(false)} title="New workflow">
      {WORKFLOW_TEMPLATES.map((template) => <SheetRow key={template.name} label={template.name} description={template.about} onPress={() => start(template.name)} />)}
      <SheetRow label="Start empty" description="Build your own steps" onPress={() => start()} />
    </Sheet>
  </View>;
}
/** Where the work goes after a step, when it is not simply the next one. */
function routeNote(transition: WorkflowStage['transition'], stage: number): string | null {
  if (!transition || transition.type === 'next') return null;
  if (transition.type === 'onResult' && transition.onFail.type === 'stage' && transition.onFail.index <= stage) {
    return transition.onFail.index === stage ? 'Repeats until it passes' : `Goes back to step ${transition.onFail.index + 1} until it passes`;
  }
  return workflowTransition(transition);
}
const TABS = ['Workflows', 'Routines', 'Runs'] as const;
const styles = StyleSheet.create({
  screen: { flex: 1 }, content: { width: '100%', maxWidth: 1000, alignSelf: 'center', paddingHorizontal: 16 },
  header: { gap: 4, paddingBottom: 12 },
  toolbar: { flexDirection: 'row', flexWrap: 'wrap', gap: 8, alignItems: 'center' },
  grow: { flex: 1 }, loading: { padding: 32 },
  run: { alignItems: 'center', height: 48, justifyContent: 'center', width: 44 },
  toggle: { alignItems: 'center', flexDirection: 'row', gap: 12, minHeight: 48 },
  body: { ...Type.body }, small: { ...Type.meta },
  instructions: { borderTopWidth: StyleSheet.hairlineWidth, gap: 14, paddingTop: 14 },
  stage: { flexDirection: 'row', gap: 12 },
  stageNumber: { ...Type.body, fontVariant: ['tabular-nums'], minWidth: 20, textAlign: 'center' },
  stageCopy: { flex: 1, gap: 2, minWidth: 0 },
});
