import { useEffect, useState } from 'react';
import { TextInput } from 'react-native';

import type { RenameDialogProps } from './rename-dialog.types';
import { Sheet } from './sheet';
import { WorkbenchButton } from './workbench';
import { useTheme } from '@/hooks/use-theme';

/** The browser has no native text dialog. */
export function RenameDialog({ visible, initialValue, onSubmit, onDismiss }: RenameDialogProps) {
  const theme = useTheme();
  const [value, setValue] = useState(initialValue);
  useEffect(() => { if (visible) setValue(initialValue); }, [visible, initialValue]);
  return <Sheet visible={visible} title="Rename" onDismiss={onDismiss}>
    <TextInput value={value} onChangeText={setValue} accessibilityLabel="Name" style={{ color: theme.text, padding: 12 }} />
    <WorkbenchButton label="Save" primary disabled={!value.trim()} onPress={() => void onSubmit(value.trim())} />
  </Sheet>;
}
