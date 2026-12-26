import { Stack } from "expo-router";
import { ScrollView, Text } from "react-native";
import { useTheme } from "@/hooks/use-theme";
import { Type } from "@/constants/theme";

export default function SpeechSettings() {
  const theme = useTheme();
  return (
    <ScrollView style={{ backgroundColor: theme.background }} contentContainerStyle={{ padding: 16, gap: 12 }}>
      <Stack.Screen options={{ title: "Dictation" }} />
      <Text style={{ color: theme.text, ...Type.title, fontWeight: "600" }}>Parakeet TDT-CTC 110M</Text>
      <Text style={{ color: theme.textSecondary, ...Type.body }}>
        Record with the microphone in a task. When you stop, your computer transcribes the recording locally. Keep it on and connected.
      </Text>
      <Text style={{ color: theme.textSecondary, ...Type.body }}>
        On first use, Ion downloads and verifies about 146 MB on the computer. You can prepare it in desktop Settings → Models &amp; Speech. Later transcriptions use the saved model.
      </Text>
      <Text style={{ color: theme.textSecondary, ...Type.body }}>
        Parakeet transcribes English with punctuation. Other languages are unavailable. Review and edit the transcript before sending it to an agent.
      </Text>
    </ScrollView>
  );
}
