import type { ProviderKind } from '@waku/client';
import { Pressable, StyleSheet, Text, View } from 'react-native';

import { AppSymbol } from './app-symbol';
import { ProviderIcon } from './provider-icon';
import { WorkbenchButton } from './workbench';
import { Radius, Type } from '@/constants/theme';
import { useTheme } from '@/hooks/use-theme';

type SymbolName = Parameters<typeof AppSymbol>[0]['name'];
export type ApprovalAction = { label: string; onPress: () => void; disabled?: boolean };

/**
 * A request waiting on the user: what it is and who asks, the question, the
 * proposal, then the answers. Pressing the text opens the full request.
 */
export function ApprovalCard({ kind, icon, requester, title, time, detail, approve, reject, open }: {
  kind: string;
  icon: SymbolName;
  requester?: { name: string; provider?: ProviderKind | null } | null;
  title: string;
  /** Relative age, e.g. "15m ago". */
  time?: string | null;
  detail?: string | null;
  approve?: ApprovalAction | null;
  reject?: ApprovalAction | null;
  open?: (() => void) | null;
}) {
  const theme = useTheme();
  const summary = [kind, title, requester ? `Requested by ${requester.name}` : null, time].filter(Boolean).join(', ');
  return (
    <View style={[styles.card, { backgroundColor: theme.ticket, borderColor: theme.ticketBorder }]}>
      <Pressable accessibilityRole={open ? 'button' : undefined} accessibilityLabel={summary}
        accessibilityHint={open ? 'Opens the full request' : undefined} disabled={!open} onPress={open ?? undefined}
        style={({ pressed }) => [styles.head, pressed && { backgroundColor: theme.overlay }]}>
        <View style={styles.source}>
          <AppSymbol name={icon} size={16} tintColor={theme.warning} />
          <Text style={[styles.kind, { color: theme.text }]}>{kind}</Text>
          {requester?.provider && <ProviderIcon provider={requester.provider} size={13} />}
          <Text numberOfLines={1} style={[styles.from, { color: theme.textTertiary }]}>{[requester?.name, time].filter(Boolean).join(' · ')}</Text>
        </View>
        <Text style={[styles.title, { color: theme.text }]}>{title}</Text>
        {detail ? <Text numberOfLines={4} style={[styles.detail, { color: theme.textSecondary }]}>{detail}</Text> : null}
      </Pressable>
      {(approve || reject) && (
        <View style={styles.footer}>
          {approve && <WorkbenchButton label={approve.label} primary disabled={approve.disabled} onPress={approve.onPress} />}
          {reject && <WorkbenchButton label={reject.label} disabled={reject.disabled} onPress={reject.onPress} />}
        </View>
      )}
    </View>
  );
}

const styles = StyleSheet.create({
  card: { borderRadius: Radius.large, borderWidth: StyleSheet.hairlineWidth, overflow: 'hidden' },
  head: { gap: 6, padding: 16 },
  source: { alignItems: 'center', flexDirection: 'row', gap: 6, minWidth: 0 },
  kind: { ...Type.meta, fontWeight: '600' },
  from: { ...Type.meta, flexShrink: 1 },
  title: { ...Type.title, fontWeight: '500' },
  detail: { ...Type.body },
  footer: { alignItems: 'center', flexDirection: 'row', flexWrap: 'wrap', gap: 8, paddingBottom: 16, paddingHorizontal: 16 },
});
