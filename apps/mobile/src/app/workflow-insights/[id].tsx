import AsyncStorage from '@react-native-async-storage/async-storage';
import type { Workflow } from '@waku/client';
import { Stack, router, useLocalSearchParams } from 'expo-router';
import { useState } from 'react';
import { ActivityIndicator, Alert, RefreshControl, ScrollView, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { AppSymbol } from '@/components/app-symbol';
import { ConnectionBanner } from '@/components/connection-banner';
import { useScreenHeaderInset } from '@/components/screen-header';
import { WorkbenchButton, WorkbenchCard, WorkbenchState } from '@/components/workbench';
import { MonoFont, Radius, Type } from '@/constants/theme';
import { useAutomationQuery } from '@/hooks/use-automation-query';
import { useTheme } from '@/hooks/use-theme';
import { comparison, draftSuggestion, durationLabel, insightsBasis, noSuggestion, stepOutcome } from '@/lib/workflow-insights';

function compact(tokens: number): string {
  if (tokens >= 1_000_000) return `${Number((tokens / 1_000_000).toFixed(1))}M`;
  return tokens >= 1_000 ? `${Math.round(tokens / 1_000)}k` : String(tokens);
}

/** How a workflow has been doing, and one thing to try. */
export default function WorkflowInsightsScreen() {
  const { id } = useLocalSearchParams<{ id: string }>();
  const theme = useTheme();
  const insets = useSafeAreaInsets();
  const header = useScreenHeaderInset();
  const [message, setMessage] = useState<string | null>(null);
  const state = useAutomationQuery(['insights', id], async client => {
    const [answer, control] = await Promise.all([client.request({ type: 'getWorkflowInsights', id }), client.request({ type: 'loadWorkspaceControl' })]);
    if (answer.type !== 'workflowInsights' || control.type !== 'workspaceControl') throw new Error('Could not load insights. Pull to refresh.');
    const workflow = control.snapshot.records.find((r): r is Workflow & { kind: 'workflow' } => r.kind === 'workflow' && r.id === id);
    if (!workflow) throw new Error('This workflow no longer exists.');
    return { insights: answer.insights, workflow, revision: control.snapshot.revision };
  }, { poll: false });
  const { data, query, daemon } = state;
  const insights = data?.insights;
  const owner = `${daemon.activeProfile?.id}:${daemon.activeProfile?.address}`;
  const edit = () => router.push({ pathname: '/automation-editor', params: { id, kind: 'workflow' } });

  async function review(replace = false) {
    const suggestion = insights?.suggestion;
    if (!data || !suggestion) return;
    if (suggestion.instructions === null) { edit(); return; }
    setMessage(null);
    try {
      if (await draftSuggestion(AsyncStorage, owner, data.workflow, data.revision, suggestion, replace)) edit();
      else Alert.alert('You have unsaved edits', 'This phone already keeps changes to this workflow that you have not saved.', [
        { text: 'Open my edits', onPress: edit },
        { text: 'Replace them', style: 'destructive', onPress: () => void review(true) },
        { text: 'Cancel', style: 'cancel' },
      ]);
    } catch (cause) { setMessage(cause instanceof Error ? cause.message : String(cause)); }
  }

  const change = insights && comparison(insights);
  const longest = Math.max(0, ...(insights?.steps.map(step => step.seconds ?? 0) ?? []));
  const waiting = insights?.waitingSeconds ?? 0;
  const figures: [string, string][] = insights ? [
    [`${insights.completed} of ${insights.runs}`, ['finished', insights.stopped ? `${insights.stopped} stopped` : null, insights.open ? `${insights.open} open` : null].filter(Boolean).join(' · ')],
    ...(insights.seconds === null ? [] : [[durationLabel(insights.seconds), waiting >= 60 ? `typical · ${durationLabel(waiting)} waiting for you` : 'a typical run'] as [string, string]]),
    ...(insights.completed ? [[insights.tokens === null ? '—' : compact(insights.tokens), insights.tokens === null ? 'tokens not reported' : 'tokens a run'] as [string, string]] : []),
  ] : [];

  return (
    <ScrollView style={{ backgroundColor: theme.background }}
      contentContainerStyle={[styles.content, { paddingTop: header + 8, paddingBottom: insets.bottom + 24 }]}
      refreshControl={<RefreshControl refreshing={query.isFetching && Boolean(data)} onRefresh={() => void query.refetch()} tintColor={theme.textSecondary} />}>
      <Stack.Screen options={{ title: data?.workflow.name ?? 'Insights' }} />
      <ConnectionBanner />
      {(message ?? query.error?.message) && <Text accessibilityRole="alert" style={[styles.body, { color: theme.danger }]}>{message ?? query.error?.message}</Text>}
      {!insights ? (query.error ? null : daemon.phase !== 'connected'
        ? <WorkbenchState icon={{ android: 'link_off', web: 'link_off' }} title="Connect to your computer" detail="Insights are worked out there." />
        : <ActivityIndicator accessibilityLabel="Loading insights" color={theme.accent} style={styles.loading} />)
        : insights.runs === 0 ? <WorkbenchState icon={{ android: 'bar_chart', web: 'bar_chart' }} title="No runs yet"
          detail="Run this workflow a few times. Then you see which step fails, what it costs, and one thing to try." />
          : <>
            <Text style={[styles.body, { color: theme.textSecondary }]}>{insightsBasis(insights)}</Text>
            {insights.suggestion ? <WorkbenchCard>
              <View style={styles.suggestion}>
                <AppSymbol name={{ ios: 'sparkles', android: 'auto_awesome', web: 'auto_awesome' }} size={20} tintColor={theme.accent} />
                <View style={styles.copy}>
                  <Text style={[styles.title, { color: theme.text }]}>{insights.suggestion.reason}</Text>
                  <Text style={[styles.body, { color: theme.textSecondary }]}>{insights.suggestion.advice}</Text>
                </View>
              </View>
              <WorkbenchButton label={insights.suggestion.instructions === null ? 'Edit workflow' : 'Review the change'}
                primary={insights.suggestion.instructions !== null} disabled={!state.fresh} onPress={() => void review()} />
            </WorkbenchCard> : <Text style={[styles.body, { color: theme.textSecondary }]}>{noSuggestion(insights)}</Text>}
            <View style={styles.figures}>
              {figures.map(([value, label]) => <View key={label} accessible accessibilityLabel={`${value} ${label}`} style={styles.figure}>
                <Text style={[styles.value, { color: theme.text }]}>{value}</Text>
                <Text style={[styles.small, { color: theme.textTertiary }]}>{label}</Text>
              </View>)}
            </View>
            {change && <View style={styles.change}>
              <AppSymbol name={change.better === false ? { ios: 'exclamationmark.triangle', android: 'warning', web: 'warning' } : { ios: 'checkmark', android: 'check', web: 'check' }}
                size={18} tintColor={change.better === null ? theme.textTertiary : change.better ? theme.success : theme.warning} />
              <Text style={[styles.body, styles.copy, { color: theme.textSecondary }]}>{change.text}</Text>
            </View>}
            <View style={[styles.steps, { backgroundColor: theme.ticket, borderColor: theme.ticketBorder }]}>
              {insights.steps.map((step, index) => {
                const commands = data.workflow.stages[index]?.action?.type === 'check';
                const spent = [step.seconds === null ? null : durationLabel(step.seconds), commands || step.tokens === null ? null : `${compact(step.tokens)} tokens`].filter(Boolean).join(' · ');
                return <View key={index} accessible accessibilityLabel={`Step ${index + 1}, ${step.title}. ${stepOutcome(step)}. ${spent}`}
                  style={[styles.step, index > 0 && { borderTopColor: theme.border, borderTopWidth: StyleSheet.hairlineWidth }]}>
                  <View style={styles.line}>
                    <Text numberOfLines={1} style={[styles.title, styles.copy, { color: theme.text }]}>{index + 1}. {step.title}</Text>
                    <Text style={[styles.small, { color: theme.textTertiary }]}>{spent}</Text>
                  </View>
                  <View style={[styles.track, { backgroundColor: theme.overlay }]}>
                    {step.seconds !== null && longest > 0 && <View style={[styles.fill, { backgroundColor: theme.accent, width: `${Math.max(1, Math.round(100 * step.seconds / longest))}%` }]} />}
                  </View>
                  <Text style={[styles.body, { color: step.failed ? theme.warning : theme.textSecondary }]}>{stepOutcome(step)}</Text>
                  {step.failingCommand && <Text numberOfLines={1} style={[styles.command, { color: theme.textTertiary }]}>{step.failingCommand}</Text>}
                </View>;
              })}
            </View>
            <Text style={[styles.small, { color: theme.textTertiary }]}>Time and tokens are for one typical run, with all its rounds.</Text>
          </>}
    </ScrollView>
  );
}

const styles = StyleSheet.create({
  content: { alignSelf: 'center', gap: 16, maxWidth: 800, paddingHorizontal: 16, width: '100%' },
  loading: { padding: 32 },
  body: { ...Type.body }, small: { ...Type.meta }, title: { ...Type.title, fontWeight: '500' },
  copy: { flex: 1, gap: 4, minWidth: 0 },
  suggestion: { flexDirection: 'row', gap: 12 },
  figures: { flexDirection: 'row', gap: 12 },
  figure: { flex: 1, gap: 2 },
  value: { ...Type.heading, fontVariant: ['tabular-nums'], fontWeight: '600' },
  change: { flexDirection: 'row', gap: 10 },
  steps: { borderRadius: Radius.large, borderWidth: StyleSheet.hairlineWidth, overflow: 'hidden' },
  step: { gap: 6, paddingHorizontal: 14, paddingVertical: 12 },
  line: { alignItems: 'center', flexDirection: 'row', gap: 12 },
  track: { borderRadius: Radius.pill, height: 3, overflow: 'hidden' },
  fill: { borderRadius: Radius.pill, height: 3 },
  command: { fontFamily: MonoFont, ...Type.meta },
});
