import { StyleSheet, Text, View } from 'react-native';

import { AppSymbol } from './app-symbol';
import { Radius, Type } from '@/constants/theme';
import { useTheme } from '@/hooks/use-theme';
import { TICKET_LABELS, type TicketState } from '@/lib/ticket';

type SymbolName = Parameters<typeof AppSymbol>[0]['name'];
export type PillTone = 'accent' | 'neutral' | 'success' | 'danger' | 'warning';
export type TicketStatus = { label: string; icon: SymbolName; tone: PillTone };

const STATE_ICONS: Record<TicketState, SymbolName> = {
  needsYou: { android: 'warning', web: 'warning' },
  working: { android: 'progress_activity', web: 'progress_activity' },
  background: { android: 'hourglass_empty', web: 'hourglass_empty' },
  failed: { android: 'close', web: 'close' },
  stopped: { android: 'stop_circle', web: 'stop_circle' },
  ready: { android: 'check', web: 'check' },
};
const STATE_TONES: Record<TicketState, PillTone> = {
  needsYou: 'warning', working: 'accent', background: 'neutral', failed: 'danger', stopped: 'neutral', ready: 'success',
};

export function ticketStatus(state: TicketState): TicketStatus {
  return { label: TICKET_LABELS[state], icon: STATE_ICONS[state], tone: STATE_TONES[state] };
}

/** Icon + label pill; the label always carries the meaning, the hue only echoes it. */
export function StatusPill({ label, icon, tone }: TicketStatus) {
  const theme = useTheme();
  const [color, fill] = {
    accent: [theme.accent, theme.accentSoft],
    neutral: [theme.textSecondary, theme.overlayStrong],
    success: [theme.success, theme.successSoft],
    danger: [theme.danger, theme.dangerSoft],
    warning: [theme.warning, theme.warningSoft],
  }[tone];
  return (
    <View style={[styles.pill, { backgroundColor: fill }]}>
      <AppSymbol name={icon} size={13} tintColor={color} />
      <Text numberOfLines={1} style={[styles.pillLabel, { color }]}>{label}</Text>
    </View>
  );
}

/** Just the icon, in the state's color: the leading mark of a row. */
export function StatusMark({ icon, tone, size = 20 }: Pick<TicketStatus, 'icon' | 'tone'> & { size?: number }) {
  return <AppSymbol name={icon} size={size} tintColor={useToneColor(tone)} />;
}

/** Just the word, for the trailing edge of a row. The hue only echoes it. */
export function StatusText({ label, tone }: Pick<TicketStatus, 'label' | 'tone'>) {
  return <Text numberOfLines={1} style={[styles.word, { color: useToneColor(tone) }]}>{label}</Text>;
}

function useToneColor(tone: PillTone): string {
  const theme = useTheme();
  return { accent: theme.accent, neutral: theme.textTertiary, success: theme.success, danger: theme.danger, warning: theme.warning }[tone];
}

const styles = StyleSheet.create({
  pill: {
    alignItems: 'center',
    borderRadius: Radius.pill,
    flexDirection: 'row',
    flexShrink: 0,
    gap: 4,
    maxWidth: 170,
    minHeight: 24,
    paddingHorizontal: 9,
  },
  pillLabel: { ...Type.meta, fontWeight: '600' },
  word: { ...Type.meta, flexShrink: 0, fontWeight: '500', maxWidth: 140, paddingRight: 8 },
});
