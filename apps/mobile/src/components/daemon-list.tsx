import { ActivityIndicator, Pressable, StyleSheet, Text, View } from 'react-native';

import { AppSymbol } from '@/components/app-symbol';
import { ConnectionStatus, connectionPhaseLabel } from '@/components/connection-status';
import { DaemonAvatar } from '@/components/daemon-avatar';
import { Radius, Type } from '@/constants/theme';
import { SelectedCheck } from '@/components/sheet';
import { useTheme } from '@/hooks/use-theme';
import { useDaemon } from '@/lib/daemon-context';
import { displayHost, type DaemonProfile } from '@/lib/daemon-profile';

export function DaemonList({
  onEdit,
  onSelect,
  selectingId = null,
}: {
  onEdit?: (profile: DaemonProfile) => void;
  onSelect: (profile: DaemonProfile) => void;
  selectingId?: string | null;
}) {
  const theme = useTheme();
  const daemon = useDaemon();
  return (
    <View
      style={[
        styles.group,
        { backgroundColor: theme.ticket, borderColor: theme.ticketBorder },
      ]}>
      {daemon.profiles.map((profile, index) => {
        const active = profile.id === daemon.activeProfile?.id;
        const selecting = profile.id === selectingId;
        return (
          <View key={profile.id}>
            <View style={styles.row}>
              <Pressable
                accessibilityHint="Switches to this computer"
                accessibilityLabel={`${profile.name}, ${displayHost(profile.address)}, ${
                  active ? connectionPhaseLabel(daemon.phase) : 'saved computer'
                }`}
                accessibilityRole="button"
                accessibilityState={{ selected: active }}
                onPress={() => onSelect(profile)}
                style={({ pressed }) => [
                  styles.rowMain,
                  { backgroundColor: pressed ? theme.overlayStrong : 'transparent' },
                ]}>
                <DaemonAvatar name={profile.name} size={36} />
                <View style={styles.copy}>
                  <View style={styles.nameLine}>
                    <Text numberOfLines={1} style={[styles.name, { color: theme.text }]}>
                      {profile.name}
                    </Text>
                    {active && <ConnectionStatus compact phase={daemon.phase} />}
                  </View>
                  <Text numberOfLines={1} style={[styles.host, { color: theme.textSecondary }]}>
                    {displayHost(profile.address)}
                  </Text>
                </View>
                {selecting ? (
                  <ActivityIndicator color={theme.accent} size="small" />
                ) : active ? (
                  <SelectedCheck />
                ) : null}
              </Pressable>
              {onEdit && (
                <Pressable
                  accessibilityLabel={`Options for ${profile.name}`}
                  accessibilityRole="button"
                  onPress={() => onEdit(profile)}
                  style={({ pressed }) => [styles.infoButton, { opacity: pressed ? 0.45 : 1 }]}>
                  <AppSymbol
                    name={{ ios: 'ellipsis', android: 'more_horiz', web: 'more_horiz' }}
                    size={20}
                    tintColor={theme.textSecondary}
                  />
                </Pressable>
              )}
            </View>
            {index < daemon.profiles.length - 1 && (
              <View style={[styles.separator, { backgroundColor: theme.separator }]} />
            )}
          </View>
        );
      })}
    </View>
  );
}

const styles = StyleSheet.create({
  group: {
    borderWidth: StyleSheet.hairlineWidth,
    borderRadius: Radius.large,
    overflow: 'hidden',
  },
  row: { alignItems: 'stretch', flexDirection: 'row', minHeight: 64 },
  rowMain: {
    alignItems: 'center',
    flex: 1,
    flexDirection: 'row',
    gap: 12,
    minWidth: 0,
    paddingLeft: 12,
    paddingRight: 10,
    paddingVertical: 9,
  },
  copy: { flex: 1, minWidth: 0 },
  nameLine: { alignItems: 'center', flexDirection: 'row', gap: 8 },
  name: { flexShrink: 1, fontSize: Type.title.fontSize, fontWeight: '500' },
  host: { fontSize: Type.meta.fontSize, marginTop: 3 },
  infoButton: { alignItems: 'center', justifyContent: 'center', minWidth: 48, minHeight: 48, marginLeft: 8 },
  separator: { height: StyleSheet.hairlineWidth, marginLeft: 60 },
});
