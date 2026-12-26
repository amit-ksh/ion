import type { AutomationRun } from '@waku/client';
import { StyleSheet, Text, View } from 'react-native';

import { AppSymbol } from './app-symbol';
import { StatusMark, type TicketStatus } from './ticket-card';
import { Radius, Type } from '@/constants/theme';
import { useTheme } from '@/hooks/use-theme';
import { automationStatus } from '@/lib/automation-api';

type SymbolName = Parameters<typeof AppSymbol>[0]['name'];
const ICONS: Record<AutomationRun['status'], SymbolName> = {
  running: { ios: 'arrow.triangle.2.circlepath', android: 'progress_activity', web: 'progress_activity' },
  waitingDecision: { ios: 'exclamationmark.triangle', android: 'warning', web: 'warning' },
  blocked: { ios: 'exclamationmark.circle', android: 'error', web: 'error' },
  completed: { ios: 'checkmark', android: 'check', web: 'check' },
  canceled: { ios: 'stop.circle', android: 'block', web: 'block' },
  skipped: { ios: 'forward', android: 'skip_next', web: 'skip_next' },
};
const TONES: Record<AutomationRun['status'], TicketStatus['tone']> = {
  running: 'accent', waitingDecision: 'warning', blocked: 'danger', completed: 'success', canceled: 'neutral', skipped: 'neutral',
};

/** Status pill for a workflow or routine run, labelled like the desktop. */
export function runStatus(status: AutomationRun['status']): TicketStatus {
  return { label: automationStatus(status), icon: ICONS[status], tone: TONES[status] };
}

/** The run's state as the leading mark of its row. */
export function RunStatusIcon({ status }: { status: AutomationRun['status'] }) {
  return <StatusMark icon={ICONS[status]} tone={TONES[status]} />;
}

/** One segment per stage: done, current, skipped or still ahead. */
export function StageProgress({ run }: { run: AutomationRun }) {
  const theme = useTheme();
  const done = run.stages.filter(stage => stage.completed).length;
  if (!run.stages.length) return null;
  const live = run.status !== 'completed' && run.status !== 'canceled';
  // Lime only when the current stage needs you; a stage in progress is a
  // lighter stroke of the done color, so it reads apart from a finished one.
  const segmentStyle = (stage: AutomationRun['stages'][number], index: number) =>
    stage.completed ? { backgroundColor: theme.accent }
      : stage.skipped ? { backgroundColor: theme.borderStrong }
        : index === run.currentStage && run.status === 'waitingDecision' ? { backgroundColor: theme.primary }
          : index === run.currentStage && live ? { backgroundColor: theme.accent, opacity: 0.4 }
            : { backgroundColor: theme.overlayStrong };
  return (
    <View accessible accessibilityLabel={`${done} of ${run.stages.length} stages complete`} style={styles.progress}>
      <View style={styles.track}>
        {run.stages.map((stage, index) => (
          <View key={stage.teamRunId || index} style={[styles.segment, segmentStyle(stage, index)]} />
        ))}
      </View>
      <Text style={[styles.count, { color: theme.textTertiary }]}>{done}/{run.stages.length}</Text>
    </View>
  );
}

const styles = StyleSheet.create({
  progress: { alignItems: 'center', flexDirection: 'row', gap: 10 },
  track: { flex: 1, flexDirection: 'row', gap: 3 },
  segment: { borderRadius: Radius.pill, flex: 1, height: 3 },
  count: { ...Type.meta, fontVariant: ['tabular-nums'] },
});
