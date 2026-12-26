import type {
  ExecutionEnvironment,
  ProviderKind,
  UsageCost,
  UsageLedgerKind,
  UsageMoney,
} from "@waku/client";
import { router } from "expo-router";
import { useEffect, useState } from "react";
import { FlatList, RefreshControl, ScrollView, StyleSheet, Text, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { ArtifactFilter } from "@/components/artifact-filter";
import { AutomationButton } from "@/components/automation-controls";
import { ConnectionBanner } from "@/components/connection-banner";
import { EntityRow, rowPosition } from "@/components/entity-row";
import { ProviderIcon } from "@/components/provider-icon";
import { SegmentedTabs } from "@/components/segmented-tabs";
import { WorkbenchState } from "@/components/workbench";
import { useScreenHeaderInset } from "@/components/screen-header";
import { useAutomationQuery } from "@/hooks/use-automation-query";
import { useTaskState } from "@/hooks/use-daemon-data";
import { useTheme } from "@/hooks/use-theme";
import { relativeTimeLabel } from "@/lib/time-labels";
import { Type, Radius } from "@/constants/theme";
const HARNESSES: [ProviderKind | null, string][] = [
  [null, "All harnesses"],
  ["nebius", "Ion Agent"],
  ["claude", "Claude"],
  ["codex", "Codex"],
  ["openCode", "OpenCode"],
  ["openCode2", "OpenCode 2"],
  ["antigravity", "Antigravity"],
  ["deepSeek", "DeepSeek"],
  ["grok", "Grok"],
  ["kimi", "Kimi"],
  ["fx", "Fx"],
  ["pi", "Pi"],
  ["ohMyPi", "Oh My Pi"],
  ["amp", "Amp"],
  ["cursor", "Cursor"],
];
const KINDS: [UsageLedgerKind | null, string][] = [
  [null, "All usage"],
  ["modelCall", "Team model calls"],
  ["soloModelCall", "Task model calls"],
  ["remoteCommand", "Remote commands"],
];
const ENVIRONMENTS: [ExecutionEnvironment | null, string][] = [
  [null, "All environments"],
  ["local", "Local"],
  ["nebiusSandbox", "Nebius"],
];
function money(amount: UsageMoney) {
  return `${amount.currency} ${(amount.micros / 1_000_000).toFixed(4)}`;
}
function costLabel(cost: UsageCost) {
  return `${money(cost.amount)} · ${cost.quality === "estimated" ? "Estimated" : "Reported"} · ${cost.finality === "final" ? "Final" : "Provisional"}`;
}
const RANGES = ["24 hours", "7 days", "30 days", "All time"] as const;
const RANGE_HOURS: Record<(typeof RANGES)[number], number | null> = { "24 hours": 24, "7 days": 168, "30 days": 720, "All time": null };
export default function UsageScreen() {
  const theme = useTheme();
  const insets = useSafeAreaInsets();
  const header = useScreenHeaderInset();
  const tasks = useTaskState();
  const [project, setProject] = useState<string | null>(null);
  const [task, setTask] = useState<string | null>(null);
  const [agent, setAgent] = useState<string | null>(null);
  const [provider, setProvider] = useState<ProviderKind | null>(null);
  const [environment, setEnvironment] = useState<ExecutionEnvironment | null>(
    null,
  );
  const [kind, setKind] = useState<UsageLedgerKind | null>(null);
  const [model, setModel] = useState<string | null>(null);
  const [since, setSince] = useState<number | null>(null);
  const [range, setRange] = useState<(typeof RANGES)[number]>("All time");
  const [after, setAfter] = useState<number | null>(null);
  const [previous, setPrevious] = useState<(number | null)[]>([]);
  const state = useAutomationQuery(
    [
      "usage",
      project,
      task,
      agent,
      provider,
      environment,
      kind,
      model,
      since,
      after,
    ],
    async (client) => {
      const response = await client.request({
        type: "loadUsageLedger",
        query: {
          projectId: project,
          taskId: task,
          agentId: agent,
          provider,
          environment,
          kind,
          model,
          since,
          after,
          limit: 32,
        },
      });
      if (response.type !== "usageLedger")
        throw new Error("Unexpected usage response. Refresh to retry.");
      return response.page;
    },
  );
  const { daemon, data: page, query, fresh } = state;
  const scope = `${daemon.activeProfile?.id}:${daemon.activeProfile?.address}:${daemon.connections}`;
  useEffect(() => {
    setProject(null);
    setTask(null);
    setAgent(null);
    setProvider(null);
    setEnvironment(null);
    setKind(null);
    setModel(null);
    setSince(null);
    setRange("All time");
    setAfter(null);
    setPrevious([]);
  }, [scope]);
  function reset() {
    setAfter(null);
    setPrevious([]);
  }
  const agents = new Map(
    page?.entries
      .filter((e) => e.agentId)
      .map((e) => [e.agentId!, e.agentName ?? "Agent"]) ?? [],
  );
  if (agent && !agents.has(agent)) agents.set(agent, "Selected agent");
  const models = [...new Set([model, ...(page?.entries.map((e) => e.model) ?? [])])]
    .flatMap((id) => id ? [{ id, name: id }] : []);
  const projects = new Map(
    tasks.data?.projects.map((p) => [p.id, p.name]) ?? [],
  );
  const named = <T extends string>(values: readonly [T | null, string][]) =>
    values.flatMap(([id, name]) => id === null ? [] : [{ id, name }]);
  const choose = <T,>(change: (value: T) => void) => (value: string | null) => {
    change(value as T);
    reset();
  };
  const busy = !tasks.data;
  const summary = page?.summary;
  const figures: [string, string][] = summary ? [
    [compact(summary.modelCalls), "Requests"],
    [compact(summary.inputTokens), "Tokens in"],
    [compact(summary.outputTokens), "Tokens out"],
  ] : [];
  return (
    <View style={{ flex: 1, backgroundColor: theme.background }}>
      <FlatList
        data={page?.entries ?? []}
        keyExtractor={(e) => String(e.sequence)}
        contentContainerStyle={[styles.content, { paddingTop: header + 8, paddingBottom: insets.bottom + 24 }]}
        refreshControl={<RefreshControl refreshing={query.isFetching} onRefresh={() => void query.refetch()} tintColor={theme.textSecondary} />}
        ListHeaderComponent={
          <View style={styles.header}>
            <ConnectionBanner />
            <SegmentedTabs tabs={RANGES} value={range} onChange={(value) => {
              const hours = RANGE_HOURS[value];
              setRange(value);
              setSince(hours ? Math.max(0, Math.floor(Date.now() / 1000) - hours * 3600) : null);
              reset();
            }} />
            {summary && (
              <View style={[styles.summary, { backgroundColor: theme.ticket, borderColor: theme.ticketBorder }]}>
                <View style={styles.figures}>
                  {figures.map(([value, label]) => (
                    <View key={label} accessible accessibilityLabel={`${label}: ${value}`} style={styles.figure}>
                      <Text style={[styles.value, { color: theme.text }]}>{value}</Text>
                      <Text style={[styles.small, { color: theme.textTertiary }]}>{label}</Text>
                    </View>
                  ))}
                </View>
                {summary.costs.map((c) => (
                  <Text key={`${c.amount.currency}:${c.quality}:${c.finality}`} style={[styles.body, { color: theme.textSecondary }]}>
                    {money(c.amount)} {c.quality} ({c.finality})
                  </Text>
                ))}
                {summary.unknownCalls > 0 && (
                  <Text style={[styles.small, { color: theme.textTertiary }]}>
                    {summary.unknownCalls.toLocaleString()} requests have not reported usage yet
                  </Text>
                )}
              </View>
            )}
            <ScrollView horizontal showsHorizontalScrollIndicator={false} style={styles.strip} contentContainerStyle={styles.filters}>
              <ArtifactFilter label="Projects" value={project} choices={tasks.data?.projects ?? []} disabled={busy} onChange={(id) => { setProject(id); setTask(null); reset(); }} />
              <ArtifactFilter label="Harnesses" value={provider} choices={named(HARNESSES)} disabled={busy} onChange={choose(setProvider)} />
              <ArtifactFilter label="Agents" value={agent} choices={[...agents].map(([id, name]) => ({ id, name }))} disabled={busy} onChange={choose(setAgent)} />
              <ArtifactFilter label="Tasks" value={task} disabled={busy} onChange={choose(setTask)}
                choices={(tasks.data?.sessions ?? []).filter((s) => !project || s.project_id === project).map((s) => ({ id: s.id, name: s.auto_title || s.title || "Task" }))} />
              <ArtifactFilter label="Models" value={model} choices={models} disabled={busy} onChange={choose(setModel)} />
              <ArtifactFilter label="Kinds" value={kind} choices={named(KINDS)} disabled={busy} onChange={choose(setKind)} />
              <ArtifactFilter label="Places" value={environment} choices={named(ENVIRONMENTS)} disabled={busy} onChange={choose(setEnvironment)} />
            </ScrollView>
            {!fresh && page && <Text style={[styles.small, { color: theme.textTertiary }]}>Saved usage · pull to update</Text>}
            {query.error && <Text accessibilityRole="alert" style={[styles.body, { color: theme.danger }]}>{query.error.message}</Text>}
          </View>
        }
        ListEmptyComponent={query.error ? null : query.isFetching ? <WorkbenchState title="Loading…" />
          : <WorkbenchState icon={{ android: "bar_chart", web: "bar_chart" }} title="No usage here" detail="Try a longer period or fewer filters." />}
        ListFooterComponent={
          <View style={styles.actions}>
            {!!previous.length && <AutomationButton label="Previous" disabled={query.isFetching || !fresh}
              onPress={() => { setAfter(previous.at(-1) ?? null); setPrevious(previous.slice(0, -1)); }} />}
            {page?.nextCursor != null && <AutomationButton label="Next" disabled={query.isFetching || !fresh}
              onPress={() => { setPrevious([...previous, after]); setAfter(page.nextCursor); }} />}
          </View>
        }
        renderItem={({ item: e, index }) => (
          <EntityRow
            position={rowPosition(index, page?.entries.length ?? 0)}
            leading={e.provider ? <ProviderIcon provider={e.provider} size={18} /> : undefined}
            title={e.model ?? (e.kind === "remoteCommand" ? "Remote command" : "Model request")}
            subtitle={`${projects.get(e.projectId) ?? "Project"} · ${e.agentName ?? "Task"} · ${relativeTimeLabel(e.startedAt ?? e.observedAt)}`}
            meta={[
              e.elapsedMilliseconds != null ? `${(e.elapsedMilliseconds / 1000).toFixed(1)}s` : null,
              e.cost ? costLabel(e.cost) : null,
              e.spendingAllowance ? `Approved up to ${money(e.spendingAllowance)}` : null,
            ].filter(Boolean).join(" · ") || null}
            trailing={<Text style={[styles.tokens, { color: theme.textSecondary }]}>
              {e.inputTokens != null && e.outputTokens != null ? compact(e.inputTokens + e.outputTokens) : "—"}
            </Text>}
            accessibilityHint="Opens the task"
            onPress={() => { if (fresh) router.push({ pathname: "/session/[id]", params: { id: e.taskId } }); }}
          />
        )}
      />
    </View>
  );
}
/** 1234567 -> 1.2M */
function compact(value: number): string {
  if (value >= 1_000_000) return `${Number((value / 1_000_000).toFixed(1))}M`;
  if (value >= 10_000) return `${Math.round(value / 1_000)}k`;
  return value.toLocaleString();
}
const styles = StyleSheet.create({
  content: { alignSelf: "center", maxWidth: 1000, paddingHorizontal: 16, width: "100%" },
  header: { gap: 12, paddingBottom: 12 },
  summary: { borderRadius: Radius.large, borderWidth: StyleSheet.hairlineWidth, gap: 10, padding: 16 },
  figures: { flexDirection: "row" },
  figure: { flex: 1, gap: 2 },
  value: { ...Type.page, fontVariant: ["tabular-nums"], fontWeight: "600" },
  // Bleeds to the screen edges so a cut-off chip reads as more.
  strip: { marginHorizontal: -16 },
  filters: { gap: 6, paddingHorizontal: 16 },
  body: { ...Type.body },
  small: { ...Type.meta },
  tokens: { ...Type.body, fontVariant: ["tabular-nums"], paddingRight: 8 },
  actions: { flexDirection: "row", flexWrap: "wrap", gap: 8 },
});
