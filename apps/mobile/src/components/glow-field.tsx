import { Platform, StyleSheet, View } from 'react-native';

import { useTheme } from '@/hooks/use-theme';

/** The same hue at zero alpha, so the fade never passes through grey. */
const clear = (color: string) => color.replace(/[\d.]+\)$/, '0)');

/**
 * The mint-to-lime glow rising from the bottom edge behind home and the
 * entry screens: two vertical fades, mint taller and lime lower, as on desktop.
 */
export function GlowField() {
  const theme = useTheme();
  const fade = (color: string) => {
    const gradient = `linear-gradient(180deg, ${clear(color)} 0%, ${color} 100%)`;
    return Platform.OS === 'web' ? { backgroundImage: gradient } : { experimental_backgroundImage: gradient };
  };
  return (
    <View pointerEvents="none" style={StyleSheet.absoluteFill}>
      <View style={[styles.layer, { height: '56%' }, fade(theme.glowMint)]} />
      <View style={[styles.layer, { height: '26%' }, fade(theme.glowLime)]} />
    </View>
  );
}

const styles = StyleSheet.create({
  layer: { bottom: 0, left: 0, position: 'absolute', right: 0 },
});
