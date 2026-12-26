import type { AssetKind } from '@waku/client';
import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { ActivityIndicator, Image, StyleSheet, Text, View } from 'react-native';
import { SvgXml } from 'react-native-svg';

import { AppSymbol } from './app-symbol';
import { MonoFont, Type } from '@/constants/theme';
import { useTheme } from '@/hooks/use-theme';
import { useDaemon } from '@/lib/daemon-context';
import { assetExtension, assetPictureQuery, drawingRatio, hasPicture, type MediaAsset } from '@/lib/project-assets';

const ICONS = { image: 'image', video: 'play_arrow', audio: 'music_note', model: 'deployed_code', page: 'language' } as const satisfies Record<AssetKind, string>;

/** The file as a picture where there is one, otherwise its kind and format.
 * Fills its parent. */
export function AssetPicture({ asset, size }: { asset: MediaAsset; size: 'thumbnail' | 'full' }) {
  const theme = useTheme();
  const daemon = useDaemon();
  const [failed, setFailed] = useState(false);
  const drawable = hasPicture(asset, size);
  const picture = useQuery(assetPictureQuery(daemon.client, daemon.activeProfile?.id, asset, drawable && daemon.phase === 'connected'));
  if (!drawable || picture.isError || failed) return (
    <View style={styles.center}>
      <AppSymbol name={{ android: ICONS[asset.kind], web: ICONS[asset.kind] }} size={size === 'full' ? 34 : 24} tintColor={theme.textTertiary} />
      <Text style={[styles.format, { color: theme.textTertiary }]}>{assetExtension(asset.path).toUpperCase()}</Text>
    </View>
  );
  if (!picture.data) return <View style={styles.center}>{size === 'full' && <ActivityIndicator color={theme.textTertiary} />}</View>;
  // A drawing reports a parse error while it renders, too early to set state.
  return picture.data.type === 'bitmap'
    ? <Image source={{ uri: picture.data.uri }} resizeMode="contain" onError={() => setFailed(true)} style={styles.fill} />
    : <Drawing xml={picture.data.xml} onError={() => queueMicrotask(() => setFailed(true))} />;
}

/** Fits the drawing's own frame into the space and hides what lies outside it. */
function Drawing({ xml, onError }: { xml: string; onError: () => void }) {
  const [space, setSpace] = useState<{ width: number; height: number } | null>(null);
  const ratio = drawingRatio(xml);
  const width = space ? Math.min(space.width, space.height * ratio) : 0;
  return (
    <View onLayout={event => setSpace(event.nativeEvent.layout)} style={[styles.fill, styles.center]}>
      {width > 0 && <View style={{ height: width / ratio, overflow: 'hidden', width }}><SvgXml xml={xml} width="100%" height="100%" onError={onError} /></View>}
    </View>
  );
}

const styles = StyleSheet.create({
  fill: { height: '100%', width: '100%' },
  center: { alignItems: 'center', flex: 1, gap: 6, justifyContent: 'center' },
  format: { fontFamily: MonoFont, ...Type.meta },
});
