import { useCallback, useEffect, useRef, useState } from 'react';
import { Alert, Text, View } from 'react-native';
import { IonMarkTile } from './ion-mark';
import { WorkbenchButton } from './workbench';
import { cloudAccount } from '@/lib/cloud-account';
import type { CloudAccountStatus } from '@/lib/cloud-account.types';
import { useTheme } from '@/hooks/use-theme';
import { Type } from '@/constants/theme';

/** The Ion account is optional: paired computers work without one. */
export function CloudAccountSection() {
  const theme = useTheme();
  const [status, setStatus] = useState<CloudAccountStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const generation = useRef(0);
  const reload = useCallback(async () => {
    const run = ++generation.current;
    const next = await cloudAccount.status().catch(() => null);
    if (run === generation.current) setStatus(next);
  }, []);
  useEffect(() => {
    void reload();
    const changed = cloudAccount.subscribe(() => void reload());
    const signedOut = cloudAccount.onSignOut(() => void reload());
    return () => {
      generation.current++;
      changed();
      signedOut();
    };
  }, [reload]);
  async function run(action: () => Promise<void>, failure: string) {
    if (busy) return;
    setBusy(true); setError(null);
    try { await action(); }
    catch (cause) { setError(cause instanceof Error ? cause.message : failure); }
    finally { setBusy(false); void reload(); }
  }
  const signIn = () => run(async () => { await cloudAccount.signIn(); }, 'Could not sign in. Try again.');
  const signOut = () => run(async () => {
    const result = await cloudAccount.signOut();
    if (!result.revoked) Alert.alert('Signed out on this phone',
      'Remote revocation could not be confirmed. Review this device when you reconnect.');
  }, 'Could not sign out. Try again.');
  // Builds without Ion Cloud have nothing to sign in to.
  const detail = status === null ? 'Checking…'
    : status.signedIn ? 'Signed in on this phone'
      : status.available ? 'Optional. Used only to manage connected apps.'
        : 'Not used in this build. Everything on your computers works without it.';
  return <View style={{ gap: 14 }}>
    <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12 }}>
      <IonMarkTile size={40} />
      <View style={{ flex: 1, gap: 2 }}>
        <Text accessibilityRole="header" style={{ color: theme.text, ...Type.title, fontWeight: '600' }}>Ion account</Text>
        <Text style={{ color: theme.textSecondary, ...Type.body }}>{detail}</Text>
      </View>
    </View>
    {status?.signedIn && <WorkbenchButton label={busy ? 'Signing out…' : 'Sign out'} disabled={busy} onPress={() => Alert.alert('Sign out?', 'Your paired computers and their tasks stay on this phone.',
      [{ text: 'Cancel', style: 'cancel' }, { text: 'Sign out', onPress: () => void signOut() }])} />}
    {status?.available && !status.signedIn && <WorkbenchButton label={busy ? 'Opening sign-in…' : 'Sign in'} disabled={busy} onPress={() => void signIn()} />}
    {(error ?? status?.problem) && <Text accessibilityRole="alert" style={{ color: theme.danger }}>{error ?? status?.problem}</Text>}
  </View>;
}
