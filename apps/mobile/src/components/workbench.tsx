import { useState, type ReactNode } from 'react';
import { Keyboard, Pressable, StyleSheet, Text, View } from 'react-native';
import { AppSymbol } from './app-symbol';
import { PressableScale } from './press-scale';
import { Radius, Type } from '@/constants/theme';
import { useTheme } from '@/hooks/use-theme';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

type SymbolName = Parameters<typeof AppSymbol>[0]['name'];

export function EditorFooter({ busy, disabled, onSave, onClose }: {
  busy: boolean; disabled: boolean; onSave: () => void; onClose: () => void;
}) {
  const theme = useTheme();
  const insets = useSafeAreaInsets();
  return <View style={{ flexDirection: 'row', gap: 8, padding: 16, paddingBottom: Math.max(insets.bottom, 16),
    backgroundColor: theme.surface, borderTopWidth: StyleSheet.hairlineWidth, borderTopColor: theme.border }}>
    <View style={{ flex: 1 }}><WorkbenchButton label={busy ? 'Saving…' : 'Save'} primary disabled={disabled} onPress={() => { Keyboard.dismiss(); onSave(); }} /></View>
    <View style={{ flex: 1 }}><WorkbenchButton label="Close" onPress={() => { Keyboard.dismiss(); onClose(); }} /></View>
  </View>;
}

export function WorkbenchButton({ label, onPress, primary = false, disabled = false, destructive = false, icon }: {
  label: string; onPress: () => void; primary?: boolean; disabled?: boolean; destructive?: boolean; icon?: SymbolName;
}) {
  const theme = useTheme();
  const [focused, setFocused] = useState(false);
  const ink = primary ? theme.onPrimary : destructive ? theme.danger : theme.text;
  return <PressableScale accessibilityRole="button" accessibilityLabel={label}
    accessibilityState={{ disabled }} disabled={disabled} focusable
    onFocus={() => setFocused(true)} onBlur={() => setFocused(false)} onPress={onPress}
    style={({ pressed }) => [styles.button, {
      backgroundColor: primary ? theme.primary : pressed ? theme.overlayStrong : theme.raised,
      borderColor: primary ? 'transparent' : theme.borderStrong,
      boxShadow: focused ? `0px 0px 0px 2px ${theme.accent}` : undefined,
      opacity: disabled ? .45 : pressed && primary ? .85 : 1,
    }]}>
    {icon && <AppSymbol name={icon} size={18} tintColor={ink} />}
    <Text numberOfLines={1} style={[styles.buttonLabel, { color: ink, fontWeight: primary ? '600' : '500' }]}>{label}</Text>
  </PressableScale>;
}

/** One flat group on the page. `flush` is for a list of rows, `dense` for a single line. */
export function WorkbenchCard({ children, flush = false, dense = false }: { children: ReactNode; flush?: boolean; dense?: boolean }) {
  const theme = useTheme();
  return <View style={[styles.card, flush && styles.flush, dense && styles.dense, { backgroundColor: theme.ticket, borderColor: theme.ticketBorder }]}>{children}</View>;
}

export function WorkbenchRow({ label, detail, icon, onPress }: {
  label: string; detail?: string; icon: SymbolName; onPress: () => void;
}) {
  const theme = useTheme();
  const [focused, setFocused] = useState(false);
  return <Pressable accessibilityRole="button" accessibilityLabel={detail ? `${label}: ${detail}` : label} focusable
    onFocus={() => setFocused(true)} onBlur={() => setFocused(false)} onPress={onPress}
    style={({ pressed }) => [styles.row, { backgroundColor: pressed ? theme.overlayStrong : 'transparent', borderColor: focused ? theme.accent : 'transparent' }]}>
    <AppSymbol name={icon} size={20} tintColor={theme.textSecondary} />
    <View style={styles.copy}><Text style={[styles.label, { color: theme.text }]}>{label}</Text>
      {detail && <Text style={[styles.detail, { color: theme.textSecondary }]}>{detail}</Text>}</View>
    <AppSymbol name={{ ios: 'chevron.right', android: 'chevron_right', web: 'chevron_right' }} size={18} tintColor={theme.textTertiary} />
  </Pressable>;
}

export function WorkbenchState({ title, detail, icon, children }: { title: string; detail?: string; icon?: SymbolName; children?: ReactNode }) {
  const theme = useTheme();
  return <View style={styles.state}>
    {icon && <View style={[styles.stateIcon, { backgroundColor: theme.overlay }]}>
      <AppSymbol name={icon} size={21} tintColor={theme.textTertiary} /></View>}
    <Text accessibilityRole="header" style={[styles.heading, { color: theme.text }]}>{title}</Text>
    {detail && <Text style={[styles.stateDetail, { color: theme.textSecondary }]}>{detail}</Text>}{children}</View>;
}

const styles = StyleSheet.create({
  button: { minHeight: 44, borderRadius: Radius.pill, borderWidth: StyleSheet.hairlineWidth, paddingHorizontal: 18, paddingVertical: 10,
    alignItems: 'center', justifyContent: 'center', flexDirection: 'row', gap: 7 },
  buttonLabel: { ...Type.body, flexShrink: 1 },
  card: { borderRadius: Radius.large, borderWidth: StyleSheet.hairlineWidth, padding: 16, gap: 12 },
  flush: { overflow: 'hidden', padding: 0, gap: 0 },
  dense: { paddingVertical: 4 },
  row: { minHeight: 54, paddingHorizontal: 14, paddingVertical: 10, borderWidth: 2, borderRadius: Radius.large, flexDirection: 'row', alignItems: 'center', gap: 14 },
  copy: { flex: 1, minWidth: 0, gap: 1 }, label: { ...Type.title },
  detail: { ...Type.body }, state: { paddingVertical: 40, paddingHorizontal: 24, alignItems: 'center', gap: 8 },
  stateIcon: { width: 44, height: 44, borderRadius: Radius.large, alignItems: 'center', justifyContent: 'center', marginBottom: 4 },
  heading: { ...Type.title, fontWeight: '500', textAlign: 'center' }, stateDetail: { ...Type.body, textAlign: 'center', maxWidth: 320, marginBottom: 6 },
});
