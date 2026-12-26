import {
  DarkTheme,
  DefaultTheme,
  Stack,
  router,
  ThemeProvider,
  type NativeStackNavigationOptions,
} from "expo-router";
import { useFonts } from "expo-font";
import * as SplashScreen from "expo-splash-screen";
import { StatusBar } from "expo-status-bar";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useEffect, useMemo } from "react";
import { Platform, StyleSheet, View, useColorScheme, useWindowDimensions } from "react-native";
import { GestureHandlerRootView } from "react-native-gesture-handler";

import { watchAccountQueries } from "@/lib/account-queries";
import { cloudAccount } from "@/lib/cloud-account";
import { Colors, MonoFont, Type } from "@/constants/theme";
import {
  HeaderAction,
  nativeHeaderButtons,
  type HeaderActionSpec,
} from "@/components/screen-header";
import { TaskDrawerHost, useTaskDrawer } from "@/components/task-drawer";
import { WorkbenchNavigation } from "@/components/workbench-navigation";
import { DaemonProvider, useDaemon } from "@/lib/daemon-context";
import { RuntimeProvider } from "@/lib/runtime-context";
import { listenForGatewayNotifications } from "@/lib/gateway-notifications";
import { MOBILE_CLOUD_SERVICES } from '@/lib/mobile-capabilities';

/** Deep links and state restores keep the new-task home as the stack anchor. */
export const unstable_settings = { anchor: "index" };

void SplashScreen.preventAutoHideAsync();
SplashScreen.setOptions({ duration: 250, fade: true });

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: 1,
      refetchOnReconnect: true,
    },
  },
});

/**
 * Native navigation bar with no background of its own: content scrolls
 * beneath it and its Liquid Glass items float. Every screen on the main path
 * shows the bar, the task list included, because that is what lets UIKit hold
 * the bar's buttons in place and crossfade them during an interactive
 * swipe-back; popping to a screen without a bar makes UIKit slide the whole
 * bar out with the page instead.
 */
const floatingHeader = {
  headerShown: true,
  headerStyle: { backgroundColor: "transparent" },
  headerTransparent: true,
} satisfies NativeStackNavigationOptions;

export default function RootLayout() {
  const colorScheme = useColorScheme();
  const colors = Colors[colorScheme === "dark" ? "dark" : "light"];
  const navigationTheme =
    colorScheme === "dark"
      ? {
          ...DarkTheme,
          colors: {
            ...DarkTheme.colors,
            background: colors.background,
            card: colors.background,
          },
        }
      : {
          ...DefaultTheme,
          colors: {
            ...DefaultTheme.colors,
            background: colors.background,
            card: colors.background,
          },
        };
  return (
    <GestureHandlerRootView style={styles.root}>
      <QueryClientProvider client={queryClient}>
        <ThemeProvider value={navigationTheme}>
          <DaemonProvider>
            <RuntimeProvider>
              <TaskDrawerHost>
                <WorkbenchShell />
              </TaskDrawerHost>
            </RuntimeProvider>
          </DaemonProvider>
          <StatusBar style={colorScheme === "dark" ? "light" : "dark"} />
        </ThemeProvider>
      </QueryClientProvider>
    </GestureHandlerRootView>
  );
}

function WorkbenchShell() {
  const { width } = useWindowDimensions();
  const expanded = Platform.OS === 'android' && width >= 600;
  return <View style={[styles.root, expanded && styles.expanded]}>
    {expanded && <WorkbenchNavigation rail />}
    <View style={styles.root}><AppNavigator /></View>
    {!expanded && <WorkbenchNavigation />}
  </View>;
}

function AppNavigator() {
  useEffect(
    () =>
      MOBILE_CLOUD_SERVICES ? listenForGatewayNotifications((destination) => {
        if (destination.scope === "inbox") router.push("/gateway-portfolio");
        else
          router.push({
            pathname: "/gateway-task/[id]",
            params: { id: destination.taskId },
          });
      }) : undefined,
    [],
  );
  // An account change never interrupts tasks on a paired computer; it only
  // replaces what the previous account could see.
  useEffect(() => watchAccountQueries(cloudAccount, queryClient), []);
  const { phase, profiles } = useDaemon();
  const [fontReady, fontError] = useFonts({ [MonoFont]: require("../../assets/fonts/JetBrainsMono-Regular.ttf") });
  const { openTaskDrawer } = useTaskDrawer();
  const colorScheme = useColorScheme();
  const theme = Colors[colorScheme === "dark" ? "dark" : "light"];
  const surfaceHeader = useMemo<NativeStackNavigationOptions>(() => ({
    ...floatingHeader,
    headerStyle: { backgroundColor: Platform.OS === 'android' ? theme.background : 'transparent' },
  }), [theme.background]);
  const daemonRoutesAvailable = phase === "booting" || profiles.length > 0;
  const drawerAction = useMemo<HeaderActionSpec>(
    () => ({
      icon: { ios: "sidebar.left", android: "menu", web: "menu" },
      label: "Task history",
      onPress: openTaskDrawer,
    }),
    [openTaskDrawer],
  );
  const drawerHeader = useMemo<NativeStackNavigationOptions>(
    () => ({
      ...surfaceHeader,
      gestureEnabled: false,
      headerLeft: () => <HeaderAction {...drawerAction} />,
      unstable_headerLeftItems: () => nativeHeaderButtons([drawerAction]),
    }),
    [drawerAction, surfaceHeader],
  );

  useEffect(() => {
    // A font that cannot load is not worth holding the app back for.
    if (phase !== "booting" && (fontReady || fontError)) void SplashScreen.hideAsync();
  }, [phase, fontReady, fontError]);

  return (
    <Stack
      screenOptions={{
        contentStyle: { backgroundColor: theme.background },
        headerBackButtonDisplayMode: "minimal",
        headerShadowVisible: false,
        headerStyle: { backgroundColor: theme.background },
        headerTintColor: theme.text,
        headerTitleStyle: { fontSize: Type.heading.fontSize, fontWeight: "600" },
      }}
    >
      <Stack.Screen
        name="index"
        options={
          daemonRoutesAvailable
            ? { ...drawerHeader, title: "Ion" }
            : { headerShown: false, title: "ion" }
        }
      />
      {/* Removing the final saved daemon also removes every daemon-backed
       * route from navigation, returning restored and open tasks to home. */}
      <Stack.Screen name="speech" options={{ title: "Dictation" }} />
      <Stack.Protected guard={daemonRoutesAvailable}>
        <Stack.Screen name="work" options={{ ...drawerHeader, title: "Work" }} />
        <Stack.Screen name="settings" options={{ ...drawerHeader, title: "Settings" }} />
        <Stack.Screen name="apps" options={{ ...surfaceHeader, title: "Apps" }} />
        <Stack.Screen name="agent-editor" options={{ ...surfaceHeader, title: "Agent" }} />
        <Stack.Screen name="team-editor" options={{ ...surfaceHeader, title: "Team" }} />
        <Stack.Screen
          name="artifacts"
          options={{ ...drawerHeader, title: "Assets" }}
        />
        <Stack.Screen name="asset" options={{ ...surfaceHeader, title: "Asset" }} />
        <Stack.Screen
          name="artifact-document"
          options={{ ...surfaceHeader, title: "Document" }}
        />
        <Stack.Screen
          name="usage"
          options={{ ...surfaceHeader, title: "Usage" }}
        />
        <Stack.Screen
          name="inbox-source"
          options={{ ...surfaceHeader, title: "Review" }}
        />
        <Stack.Protected guard={MOBILE_CLOUD_SERVICES}>
        <Stack.Screen name="cloud-deployments" options={{ title: 'Deployments' }} />
        </Stack.Protected>
        <Stack.Screen
          name="inbox"
          options={{ ...drawerHeader, title: "Inbox" }}
        />
        <Stack.Screen
          name="automations"
          options={{ ...surfaceHeader, title: "Workflows" }}
        />
        <Stack.Screen
          name="automation-editor"
          options={{ ...surfaceHeader, title: "Automation" }}
        />
        <Stack.Screen name="workflow-insights/[id]" options={{ ...surfaceHeader, title: "Insights" }} />
        <Stack.Screen
          name="automation/[id]"
          options={{ ...surfaceHeader, title: "Run" }}
        />
        <Stack.Screen
          name="daemons"
          options={{ ...surfaceHeader, title: "Computers" }}
        />
        <Stack.Screen
          name="new-task"
          options={{ ...drawerHeader, title: "Ion" }}
        />
        <Stack.Screen
          name="session/[id]"
          options={{
            ...drawerHeader,
            animation: "none",
            headerTitleAlign: "left",
            title: "Task",
          }}
        />
      </Stack.Protected>
      <Stack.Screen
        name="daemon-editor"
        options={{
          presentation: "pageSheet",
          title: "Pair a computer",
        }}
      />
      <Stack.Protected guard={MOBILE_CLOUD_SERVICES}>
      <Stack.Screen name="gateway" options={{ title: "Personal gateway" }} />
      <Stack.Screen
        name="remote-executions"
        options={{ title: "Remote executions" }}
      />
      <Stack.Screen
        name="gateway-remote-executions"
        options={{ title: "Remote executions" }}
      />
      <Stack.Screen
        name="gateway-workflow-history"
        options={{ title: "Workflow history" }}
      />
      <Stack.Screen
        name="gateway-workflow/[id]"
        options={{ title: "Workflow run" }}
      />
      <Stack.Screen
        name="gateway-workflow-evidence"
        options={{ title: "Workflow documents" }}
      />
      <Stack.Screen
        name="gateway-portfolio"
        options={{ title: "Gateway history" }}
      />
      <Stack.Screen
        name="gateway-automations"
        options={{ title: "Gateway workflows" }}
      />
      <Stack.Screen
        name="gateway-task/[id]"
        options={{ title: "Gateway task" }}
      />
      </Stack.Protected>
    </Stack>
  );
}

const styles = StyleSheet.create({
  root: { flex: 1 },
  expanded: { flexDirection: 'row' },
});
