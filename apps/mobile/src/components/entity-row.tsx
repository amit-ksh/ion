import type { ReactNode } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';

import { Radius, Type } from '@/constants/theme';
import { useTheme } from '@/hooks/use-theme';

export type RowPosition = 'only' | 'first' | 'middle' | 'last';

/** Where row `index` of `count` sits in its bordered group. */
export function rowPosition(index: number, count: number): RowPosition {
  if (count <= 1) return 'only';
  if (index === 0) return 'first';
  return index === count - 1 ? 'last' : 'middle';
}

/**
 * One record in a list. Rows of one group share a single
 * bordered, rounded container: each row draws its own slice of that border so
 * a virtualized list keeps one continuous frame with hairline dividers.
 */
export function EntityRow({
  position = 'only',
  leading,
  title,
  titleAccessory,
  subtitle,
  subtitleMark,
  meta,
  trailing,
  footer,
  subtitleLines = 1,
  selected = false,
  onPress,
  onLongPress,
  accessibilityLabel,
  accessibilityHint,
}: {
  position?: RowPosition;
  leading?: ReactNode;
  title: string;
  titleAccessory?: ReactNode;
  subtitle?: string | null;
  /** A small brand mark before the subtitle. */
  subtitleMark?: ReactNode;
  /** Metadata line under the subtitle (model, adapter, run id). */
  meta?: string | null;
  trailing?: ReactNode;
  /** Full-width content under the main line (instructions, progress). */
  footer?: ReactNode;
  /** Lines the subtitle may wrap to before it truncates. */
  subtitleLines?: number;
  selected?: boolean;
  onPress?: () => void;
  onLongPress?: () => void;
  accessibilityLabel?: string;
  accessibilityHint?: string;
}) {
  const theme = useTheme();
  const top = position === 'only' || position === 'first';
  const bottom = position === 'only' || position === 'last';
  const frame = [
    styles.frame,
    {
      backgroundColor: theme.ticket,
      borderColor: theme.ticketBorder,
      borderTopWidth: top ? StyleSheet.hairlineWidth : 0,
      borderBottomWidth: bottom ? StyleSheet.hairlineWidth : 0,
      borderTopLeftRadius: top ? Radius.large : 0,
      borderTopRightRadius: top ? Radius.large : 0,
      borderBottomLeftRadius: bottom ? Radius.large : 0,
      borderBottomRightRadius: bottom ? Radius.large : 0,
      marginBottom: bottom ? 16 : 0,
    },
  ];
  const label = accessibilityLabel ?? [title, subtitle, meta].filter(Boolean).join(', ');
  const main = (
    <View style={styles.main}>
      {leading ? <View style={styles.leading}>{leading}</View> : null}
      <View style={styles.copy}>
        <View style={styles.titleRow}>
          <Text numberOfLines={1} style={[styles.title, { color: theme.text }]}>{title}</Text>
          {titleAccessory}
        </View>
        {subtitle ? <View style={styles.subtitleRow}>
          {subtitleMark}
          <Text numberOfLines={subtitleLines} style={[styles.subtitle, { color: theme.textTertiary }]}>{subtitle}</Text>
        </View> : null}
        {meta ? <Text numberOfLines={1} style={[styles.meta, { color: theme.textTertiary }]}>{meta}</Text> : null}
      </View>
    </View>
  );
  return (
    <View style={frame}>
      {!top && <View style={[styles.divider, { backgroundColor: theme.border, marginLeft: leading ? 46 : 14 }]} />}
      <View collapsable={false} style={[styles.row, selected && { backgroundColor: theme.accentSoft }]}>
        {onPress ? (
          <Pressable
            accessibilityHint={accessibilityHint}
            accessibilityLabel={label}
            accessibilityRole="button"
            accessibilityState={{ selected }}
            onLongPress={onLongPress}
            onPress={onPress}
            style={({ pressed }) => [styles.press, pressed && { backgroundColor: theme.overlay }]}>
            {main}
          </Pressable>
        ) : (
          <View accessible accessibilityLabel={label} style={styles.press}>{main}</View>
        )}
        {trailing ? <View style={styles.trailing}>{trailing}</View> : null}
      </View>
      {footer ? <View style={styles.footer}>{footer}</View> : null}
    </View>
  );
}

const styles = StyleSheet.create({
  frame: { borderLeftWidth: StyleSheet.hairlineWidth, borderRightWidth: StyleSheet.hairlineWidth, overflow: 'hidden' },
  // Starts under the title, past the leading mark.
  divider: { height: StyleSheet.hairlineWidth },
  row: { alignItems: 'center', flexDirection: 'row', minHeight: 60 },
  press: { alignSelf: 'stretch', flex: 1, justifyContent: 'center', minHeight: 60, minWidth: 0, paddingHorizontal: 14, paddingVertical: 11 },
  main: { alignItems: 'center', flexDirection: 'row', gap: 12 },
  leading: { alignItems: 'center', flexShrink: 0, justifyContent: 'center', minWidth: 20 },
  copy: { flex: 1, gap: 2, minWidth: 0 },
  titleRow: { alignItems: 'center', flexDirection: 'row', gap: 8, minWidth: 0 },
  title: { flexShrink: 1, ...Type.title },
  subtitleRow: { alignItems: 'center', flexDirection: 'row', gap: 6, minWidth: 0 },
  subtitle: { flexShrink: 1, ...Type.body },
  meta: { ...Type.meta },
  trailing: { alignItems: 'center', flexDirection: 'row', flexShrink: 0, gap: 2, paddingRight: 6 },
  footer: { gap: 10, paddingBottom: 14, paddingHorizontal: 14 },
});
