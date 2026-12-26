import type { AgentSession } from '@waku/client';
import { router } from 'expo-router';
import { useEffect, useMemo, useState } from 'react';
import { AppState, Pressable, StyleSheet, Text, View } from 'react-native';

import { AppSymbol } from './app-symbol';
import { rowPosition } from './entity-row';
import { TaskRow } from './task-row';
import { Type } from '@/constants/theme';
import { useTaskState } from '@/hooks/use-daemon-data';
import { useTheme } from '@/hooks/use-theme';
import { useDaemon } from '@/lib/daemon-context';
import { useRuntime } from '@/lib/runtime-context';
import { railSessions } from '@/lib/ticket';

/** Most tasks home shows; the task drawer and Work keep the full history. */
const RAIL_LIMIT = 8;

/** One shared clock for the ages, parked while the app is hidden. */
function useMinuteClock() {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    let timer: ReturnType<typeof setInterval> | undefined;
    const update = (state: string | null) => {
      clearInterval(timer);
      if (state === 'active' || state === null) {
        setNow(Date.now());
        timer = setInterval(() => setNow(Date.now()), 30_000);
      }
    };
    update(AppState.currentState);
    const subscription = AppState.addEventListener('change', update);
    return () => { clearInterval(timer); subscription.remove(); };
  }, []);
  return now;
}

/** Under the prompt: what waits on the user, then the latest work. */
export function LiveWork() {
  const theme = useTheme();
  const taskState = useTaskState();
  const runtime = useRuntime();
  const { phase } = useDaemon();
  const now = useMinuteClock();
  const waits = (session: AgentSession) => session.status === 'waiting' || Boolean(runtime.permissions[session.id] || runtime.userInputs[session.id]);
  const sessions = useMemo(
    () => railSessions(taskState.data?.sessions ?? [], RAIL_LIMIT,
      session => Boolean(runtime.permissions[session.id] || runtime.userInputs[session.id])),
    [taskState.data?.sessions, runtime.permissions, runtime.userInputs],
  );
  const projects = useMemo(() => new Map(taskState.data?.projects.map(project => [project.id, project.name])), [taskState.data?.projects]);

  const groups = [
    { title: 'Needs you', sessions: sessions.filter(waits) },
    { title: 'Recent work', sessions: sessions.filter(session => !waits(session)) },
  ].filter(group => group.sessions.length);
  if (!groups.length) return (
    <Text style={[styles.empty, { color: theme.textTertiary }]}>
      {!taskState.isPending ? 'Tasks you start show up here.'
        : phase === 'connected' ? 'Loading tasks…' : 'Your tasks show here once your computer is connected.'}
    </Text>
  );
  return (
    <View>
      {groups.map((group, index) => (
        <View key={group.title}>
          <View style={styles.heading}>
            <Text accessibilityRole="header" style={[styles.title, { color: theme.text }]}>{group.title}</Text>
            {index === groups.length - 1 && (
              <Pressable accessibilityRole="button" accessibilityLabel="All tasks" hitSlop={8} onPress={() => router.push('/work')}
                style={({ pressed }) => [styles.all, { opacity: pressed ? 0.5 : 1 }]}>
                <Text style={[styles.allLabel, { color: theme.textSecondary }]}>All tasks</Text>
                <AppSymbol name={{ ios: 'chevron.right', android: 'chevron_right', web: 'chevron_right' }} size={16} tintColor={theme.textTertiary} />
              </Pressable>
            )}
          </View>
          {group.sessions.map((session, row) => (
            <TaskRow key={session.id} session={session} project={projects.get(session.project_id) ?? 'Project'} needsYou={waits(session)} grouped={waits(session)}
              now={now} position={rowPosition(row, group.sessions.length)} />
          ))}
        </View>
      ))}
    </View>
  );
}

const styles = StyleSheet.create({
  heading: { alignItems: 'center', flexDirection: 'row', justifyContent: 'space-between', minHeight: 40, paddingHorizontal: 4 },
  title: { ...Type.body, fontWeight: '600' },
  all: { alignItems: 'center', flexDirection: 'row', gap: 2, minHeight: 40 },
  allLabel: { ...Type.body },
  empty: { ...Type.body, paddingHorizontal: 24, paddingVertical: 20, textAlign: 'center' },
});
