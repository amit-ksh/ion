import { Stack, router, useLocalSearchParams } from 'expo-router';
import { useMemo } from 'react';
import { StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { AssetPicture } from '@/components/asset-picture';
import { useScreenHeaderInset } from '@/components/screen-header';
import { WorkbenchButton, WorkbenchState } from '@/components/workbench';
import { Radius, Type } from '@/constants/theme';
import { useTheme } from '@/hooks/use-theme';
import { formatBytes, hasPicture, type MediaAsset } from '@/lib/project-assets';
import { localTimeLabel } from '@/lib/time-labels';

/** One file, as large as the phone allows, and the way to put it to work. */
export default function AssetScreen() {
  const theme = useTheme();
  const insets = useSafeAreaInsets();
  const header = useScreenHeaderInset();
  const params = useLocalSearchParams<{ asset?: string }>();
  const asset = useMemo(() => {
    try { return JSON.parse(params.asset ?? '') as MediaAsset; } catch { return null; }
  }, [params.asset]);
  if (!asset?.path) return <View style={{ backgroundColor: theme.background, flex: 1, paddingTop: header }}><WorkbenchState title="This file is no longer open" /></View>;
  return (
    <View style={[styles.screen, { backgroundColor: theme.background, paddingBottom: insets.bottom + 16, paddingTop: header + 8 }]}>
      <Stack.Screen options={{ title: asset.name }} />
      <View style={[styles.picture, { backgroundColor: theme.surfaceMuted }]}><AssetPicture asset={asset} size="full" /></View>
      <View style={styles.copy}>
        <Text selectable style={[styles.path, { color: theme.text }]}>{asset.path}</Text>
        <Text style={[styles.detail, { color: theme.textTertiary }]}>{asset.projectName} · {formatBytes(asset.bytes)} · {localTimeLabel(asset.modifiedAt)}</Text>
        {!hasPicture(asset, 'full') && <Text style={[styles.detail, { color: theme.textSecondary }]}>Open this file on your computer to play or view it.</Text>}
      </View>
      <WorkbenchButton label="Use in a new task" primary icon={{ ios: 'square.and.pencil', android: 'edit_square', web: 'edit_square' }}
        onPress={() => router.push({ pathname: '/new-task', params: { project: asset.projectId, mention: asset.path } })} />
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { alignSelf: 'center', flex: 1, gap: 16, maxWidth: 1000, paddingHorizontal: 16, width: '100%' },
  picture: { borderRadius: Radius.large, flex: 1, overflow: 'hidden', padding: 12 },
  copy: { gap: 4 },
  path: { ...Type.title, fontWeight: '500' },
  detail: { ...Type.body },
});
