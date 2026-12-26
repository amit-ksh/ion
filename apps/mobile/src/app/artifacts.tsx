import { router } from "expo-router";
import { useCallback, useDeferredValue, useEffect, useMemo, useState, type ReactNode } from "react";
import { FlatList, Pressable, RefreshControl, ScrollView, StyleSheet, Text, TextInput, View, useWindowDimensions } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { AppSymbol } from "@/components/app-symbol";
import { ArtifactFilter } from "@/components/artifact-filter";
import { AssetPicture } from "@/components/asset-picture";
import { EntityRow, rowPosition } from "@/components/entity-row";
import { SegmentedTabs } from "@/components/segmented-tabs";
import { WorkbenchState } from "@/components/workbench";
import { relativeSessionTime } from "@/lib/session-presentation";
import { ASSET_KINDS, filterMedia, formatBytes, loadMedia, type MediaAsset } from "@/lib/project-assets";
import { AutomationButton } from "@/components/automation-controls";
import { ConnectionBanner } from "@/components/connection-banner";
import { useScreenHeaderInset } from "@/components/screen-header";
import { useAutomationQuery } from "@/hooks/use-automation-query";
import { useTheme } from "@/hooks/use-theme";
import { ARTIFACT_FORMATS, loadArtifactLibrary } from "@/lib/artifact-library";
import { loadTaskState } from "@/lib/daemon-api";
import { localTimeLabel } from "@/lib/time-labels";
import type { WakuClient } from "@waku/client";
import { Radius, Type } from "@/constants/theme";
// Typed against the format list so a new format cannot ship without a name;
// a missing one used to crash the Formats filter.
const NAMES: Record<(typeof ARTIFACT_FORMATS)[number], string> = {
  md: "Markdown",
  txt: "Text",
  json: "JSON",
  csv: "CSV",
  html: "HTML",
  htm: "HTML (HTM)",
  pdf: "PDF",
  docx: "Word",
  xlsx: "Excel",
  pptx: "PowerPoint",
  png: "PNG image",
  svg: "SVG image",
  xml: "XML",
  yaml: "YAML",
  yml: "YAML (YML)",
};
const formatName = (format: string) => NAMES[format as keyof typeof NAMES] ?? format.toUpperCase();
/** What agents published into the library, page by page. */
function Documents({ top }: { top: ReactNode }) {
  const theme = useTheme(),
    insets = useSafeAreaInsets(),
    header = useScreenHeaderInset();
  const [project, setProject] = useState<string | null>(null),
    [task, setTask] = useState<string | null>(null),
    [format, setFormat] = useState<string | null>(null),
    [after, setAfter] = useState<string | null>(null),
    [previous, setPrevious] = useState<(string | null)[]>([]);
  const load = useCallback(
    async (client: WakuClient) => {
      const [page, directory] = await Promise.all([
        loadArtifactLibrary(client, {
          projectId: project,
          taskId: task,
          format,
          after,
          limit: 32,
        }),
        loadTaskState(client),
      ]);
      return { page, directory };
    },
    [project, task, format, after],
  );
  const state = useAutomationQuery(
    ["artifacts", project, task, format, after],
    load,
    { poll: false },
  );
  useEffect(() => {
    setProject(null);
    setTask(null);
    setFormat(null);
    setAfter(null);
    setPrevious([]);
  }, [state.daemon.activeProfile?.id, state.daemon.activeProfile?.address]);
  const data = state.fresh && !state.query.isFetching ? state.data : undefined;
  const projects = useMemo(
    () =>
      (data?.directory.projects ?? []).map((item) => ({
        id: item.id,
        name: item.name,
      })),
    [data?.directory.projects],
  );
  const tasks = useMemo(
    () =>
      (data?.directory.sessions ?? [])
        .filter((item) => !project || item.project_id === project)
        .map((item) => ({
          id: item.id,
          name: item.auto_title || item.title || "Task",
        })),
    [data?.directory.sessions, project],
  );
  const projectNames = useMemo(
    () => new Map(projects.map((item) => [item.id, item.name])),
    [projects],
  );
  const taskNames = useMemo(
    () => new Map(tasks.map((item) => [item.id, item.name])),
    [tasks],
  );
  const busy = !state.fresh || state.query.isFetching;
  function refresh() {
    setAfter(null);
    setPrevious([]);
    if (after === null) void state.query.refetch();
  }
  return (
    <View style={{ flex: 1, backgroundColor: theme.background }}>
      <FlatList
        data={data?.page.items ?? []}
        keyExtractor={(item) => item.id}
        initialNumToRender={12}
        maxToRenderPerBatch={12}
        contentContainerStyle={[styles.list, {
          paddingTop: header + 8,
          paddingBottom: insets.bottom + 24,
        }]}
        refreshControl={
          <RefreshControl
            refreshing={state.query.isFetching}
            onRefresh={refresh}
            tintColor={theme.textSecondary}
          />
        }
        ListHeaderComponent={
          <View style={styles.header}>
            <ConnectionBanner />
            {top}
            <ScrollView horizontal showsHorizontalScrollIndicator={false} style={styles.strip} contentContainerStyle={styles.filters}>
              <ArtifactFilter label="Projects" value={project} choices={projects} disabled={busy}
                onChange={(id) => { setProject(id); setTask(null); setAfter(null); setPrevious([]); }} />
              <ArtifactFilter label="Formats" value={format} choices={ARTIFACT_FORMATS.map((id) => ({ id, name: NAMES[id] }))} disabled={busy}
                onChange={(id) => { setFormat(id); setAfter(null); setPrevious([]); }} />
              <ArtifactFilter label="Tasks" value={task} choices={tasks} disabled={busy}
                onChange={(id) => { setTask(id); setAfter(null); setPrevious([]); }} />
            </ScrollView>
            {state.query.error && (
              <Text
                accessibilityRole="alert"
                style={[styles.body, { color: theme.danger }]}
              >
                {state.query.error.message}
              </Text>
            )}
            {!!after && (
              <AutomationButton label="Reset page" onPress={refresh} />
            )}
          </View>
        }
        ListEmptyComponent={
          state.query.isFetching ? (
            <WorkbenchState title="Loading documents…" />
          ) : state.daemon.phase !== "connected" ? (
            <WorkbenchState
              icon={{ android: "link_off", web: "link_off" }}
              title="Connect to your computer"
              detail="Connect to your computer to view artifacts."
            />
          ) : state.query.error ? (
            <WorkbenchState
              icon={{ android: "cloud_off", web: "cloud_off" }}
              title="Could not load documents"
              detail="Refresh the library to retry."
            />
          ) : (
            <WorkbenchState
              icon={{ android: "description", web: "description" }}
              title="No documents yet"
              detail="No agent-published documents match these filters."
            />
          )
        }
        ListFooterComponent={
          <View style={styles.actions}>
            {previous.length > 0 && (
              <AutomationButton
                label="Previous"
                disabled={busy}
                onPress={() => {
                  setAfter(previous.at(-1) ?? null);
                  setPrevious(previous.slice(0, -1));
                }}
              />
            )}
            {data?.page.nextCursor && (
              <AutomationButton
                label="Next"
                disabled={busy}
                onPress={() => {
                  setPrevious([...previous, after]);
                  setAfter(data.page.nextCursor);
                }}
              />
            )}
          </View>
        }
        renderItem={({ item, index }) => (
          <EntityRow
            position={rowPosition(index, data?.page.items.length ?? 0)}
            leading={<AppSymbol name={FORMAT_ICON} size={20} tintColor={theme.textTertiary} />}
            title={item.name}
            subtitle={`${projectNames.get(item.projectId) ?? "Project"} · ${relativeSessionTime(item.createdAt)} · ${formatBytes(item.bytes)}`}
            accessibilityLabel={`Open ${item.name}`}
            accessibilityHint={`${formatName(item.format)}, ${formatBytes(item.bytes)}, ${localTimeLabel(item.createdAt)}`}
            onPress={() => {
              if (busy || !data || !state.fresh || !state.daemon.activeProfile)
                return;
              router.push({
                pathname: "/artifact-document",
                params: {
                  owner: state.daemon.activeProfile.id,
                  document: JSON.stringify(item),
                  address: state.daemon.activeProfile.address,
                },
              });
            }}
          />
        )}
      />
    </View>
  );
}

/** Images, video, audio, 3D files and pages, straight from the project folders. */
function Media({ top }: { top: ReactNode }) {
  const theme = useTheme();
  const insets = useSafeAreaInsets();
  const header = useScreenHeaderInset();
  const { width } = useWindowDimensions();
  const [kind, setKind] = useState<string | null>(null);
  const [project, setProject] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const search = useDeferredValue(draft);
  const state = useAutomationQuery(["media"], async (client) => {
    const { projects } = await loadTaskState(client);
    return { projects, ...await loadMedia(client, projects) };
  }, { poll: false });
  const assets = useMemo(() => filterMedia(state.data?.assets ?? [], { kind, project, search }), [state.data, kind, project, search]);
  const columns = width >= 900 ? 4 : width >= 600 ? 3 : 2;
  const filtered = Boolean(kind || project || search.trim());
  return (
    <FlatList
      key={columns}
      numColumns={columns}
      data={assets}
      keyExtractor={(item) => item.id}
      initialNumToRender={8}
      maxToRenderPerBatch={8}
      windowSize={5}
      keyboardShouldPersistTaps="handled"
      columnWrapperStyle={styles.columns}
      contentContainerStyle={[styles.list, { paddingTop: header + 8, paddingBottom: insets.bottom + 24 }]}
      refreshControl={<RefreshControl refreshing={state.query.isFetching && Boolean(state.data)} onRefresh={() => void state.query.refetch()} tintColor={theme.textSecondary} />}
      ListHeaderComponent={
        <View style={styles.header}>
          <ConnectionBanner />
          {top}
          <View style={[styles.search, { backgroundColor: theme.overlay }]}>
            <AppSymbol name={{ ios: "magnifyingglass", android: "search", web: "search" }} size={18} tintColor={theme.textTertiary} />
            <TextInput accessibilityLabel="Search assets" placeholder="Search assets" placeholderTextColor={theme.textTertiary}
              autoCapitalize="none" autoCorrect={false} selectionColor={theme.accent} value={draft} onChangeText={setDraft}
              style={[styles.searchInput, { color: theme.text }]} />
          </View>
          <ScrollView horizontal showsHorizontalScrollIndicator={false} style={styles.strip} contentContainerStyle={styles.filters}>
            <ArtifactFilter label="Types" value={kind} choices={ASSET_KINDS} disabled={!state.data} onChange={setKind} />
            <ArtifactFilter label="Projects" value={project} choices={state.data?.projects ?? []} disabled={!state.data} onChange={setProject} />
          </ScrollView>
          {state.query.error && <Text accessibilityRole="alert" style={[styles.body, { color: theme.danger }]}>{state.query.error.message}</Text>}
        </View>
      }
      ListEmptyComponent={
        state.daemon.phase !== "connected" ? (
          <WorkbenchState icon={{ android: "link_off", web: "link_off" }} title="Connect to your computer" detail="Its project files show here." />
        ) : !state.data && !state.query.error ? (
          <WorkbenchState title="Looking through your projects…" />
        ) : (
          <WorkbenchState icon={{ android: "image", web: "image" }} title={filtered ? "Nothing matches" : "No assets yet"}
            detail={filtered ? "Try another type or project." : "Images, video, audio, 3D files and pages your agents make show up here."} />
        )
      }
      ListFooterComponent={state.data?.more ? <Text style={[styles.note, { color: theme.textTertiary }]}>Showing the newest files of each project.</Text> : null}
      renderItem={({ item }) => <AssetTile asset={item} columns={columns} />}
    />
  );
}

function AssetTile({ asset, columns }: { asset: MediaAsset; columns: number }) {
  const theme = useTheme();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`${asset.name}, ${asset.projectName}`}
      onPress={() => router.push({ pathname: "/asset", params: { asset: JSON.stringify(asset) } })}
      style={({ pressed }) => [styles.tile, { maxWidth: `${100 / columns}%`, opacity: pressed ? 0.7 : 1 }]}
    >
      <View style={[styles.picture, { backgroundColor: theme.surfaceMuted }]}><AssetPicture asset={asset} size="thumbnail" /></View>
      <Text numberOfLines={1} style={[styles.name, { color: theme.text }]}>{asset.name}</Text>
      <Text numberOfLines={1} style={[styles.small, { color: theme.textTertiary }]}>{asset.projectName} · {relativeSessionTime(asset.modifiedAt)}</Text>
    </Pressable>
  );
}

const TABS = ["Media", "Documents"] as const;
export default function AssetsScreen() {
  const theme = useTheme();
  const [tab, setTab] = useState<(typeof TABS)[number]>("Media");
  const top = <SegmentedTabs tabs={TABS} value={tab} onChange={setTab} />;
  return (
    <View style={{ flex: 1, backgroundColor: theme.background }}>
      {tab === "Media" ? <Media top={top} /> : <Documents top={top} />}
    </View>
  );
}
const FORMAT_ICON = { ios: "doc.text", android: "description", web: "description" } as const;

const styles = StyleSheet.create({
  list: { width: "100%", maxWidth: 1000, alignSelf: "center", paddingHorizontal: 16 },
  header: { gap: 8, paddingBottom: 12 },
  // Bleeds to the screen edges so a cut-off chip reads as more.
  strip: { marginHorizontal: -16 },
  filters: { gap: 6, paddingHorizontal: 16 },
  search: { alignItems: "center", borderRadius: Radius.pill, flexDirection: "row", gap: 8, paddingHorizontal: 14 },
  searchInput: { flex: 1, fontSize: Type.title.fontSize, minHeight: 44, paddingVertical: 8 },
  columns: { gap: 12 },
  tile: { flex: 1, paddingBottom: 18 },
  picture: { aspectRatio: 4 / 3, borderRadius: Radius.large, overflow: "hidden", padding: 8 },
  name: { ...Type.body, fontWeight: "500", marginTop: 8 },
  small: { ...Type.meta },
  actions: { flexDirection: "row", flexWrap: "wrap", gap: 8 },
  note: { ...Type.meta, textAlign: "center" },
  body: { ...Type.body },
});
