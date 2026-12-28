import { memo, useEffect } from "react";
import invariant from "tiny-invariant";
import { ensurePanelsRegistered } from "@/panels/register-panels";
import { traceInstant } from "@/performance/native-trace";
import { WorkspaceGate } from "@/screens/workspace/gate";
import { ProjectAccessGate } from "@/screens/workspace/project-access-gate";
import { WorkspaceAccessGate } from "@/screens/workspace/workspace-access-gate";
import { useProject, useWorkspace } from "@/stores/session-store-hooks";
import { useIsProjectUnlocked } from "@/stores/project-access-store";
import { useIsWorkspaceUnlocked } from "@/stores/workspace-access-store";
import { useWorkspaceMarkdownPathOpener } from "@/screens/workspace/markdown-links";
import { WorkspaceShell } from "@/screens/workspace/shell";
import { WorkspaceSync } from "@/screens/workspace/sync";
import { useWorkspaceNewTabKeyboardAction } from "@/screens/workspace/tabs";
import { useWorkspaceScreenState } from "@/screens/workspace/use-workspace-screen-state";
import { WorkspaceActions } from "@/workspace/actions";
import { WorkspaceProvider, WorkspaceScreenModelProvider } from "@/workspace/context";
import type { WorkspaceRef } from "@/workspace/ref";
import type { WorkspaceScreenModel } from "@/workspace/screen-model";

export interface WorkspaceScreenProps {
  /** The deck slot this screen is mounted in. It outlives the workspace when a slot is rebound. */
  slotKey: string;
  workspace: WorkspaceRef;
  model: WorkspaceScreenModel;
  isFocused: boolean;
}

export const WorkspaceScreen = memo(function WorkspaceScreen({
  slotKey,
  workspace,
  model,
  isFocused,
}: WorkspaceScreenProps) {
  invariant(model.workspace === workspace, "WorkspaceScreen model must match workspace");
  // Every reader of the panel registry renders inside the workspace screen, so it registers the
  // panels before any of them renders. A reader importing the registration instead would import
  // every panel, and the panels render readers.
  ensurePanelsRegistered();
  const workspaceRecord = useWorkspace(workspace.serverId, workspace.workspaceId);
  const projectRecord = useProject(workspace.serverId, workspaceRecord?.projectId ?? null);
  const isProjectUnlocked = useIsProjectUnlocked(
    workspace.serverId,
    projectRecord?.projectId ?? "",
  );
  const isWorkspaceUnlocked = useIsWorkspaceUnlocked(workspace.serverId, workspace.workspaceId);
  useEffect(() => {
    const { serverId, workspaceId } = workspace;
    traceInstant("paseo.workspace.mount", { serverId, workspaceId });
    return () => traceInstant("paseo.workspace.unmount", { serverId, workspaceId });
  }, [workspace]);
  if (projectRecord?.locked && !isProjectUnlocked) {
    return (
      <ProjectAccessGate
        serverId={workspace.serverId}
        projectId={projectRecord.projectId}
        projectName={projectRecord.projectCustomName ?? projectRecord.projectDisplayName}
      />
    );
  }
  if (workspaceRecord?.locked && !isWorkspaceUnlocked) {
    return (
      <WorkspaceAccessGate
        serverId={workspace.serverId}
        workspaceId={workspace.workspaceId}
        workspaceName={workspaceRecord.name}
      />
    );
  }
  return (
    <WorkspaceProvider workspace={workspace}>
      <WorkspaceScreenModelProvider model={model}>
        <WorkspaceScreenContent slotKey={slotKey} isFocused={isFocused} />
      </WorkspaceScreenModelProvider>
    </WorkspaceProvider>
  );
});

function WorkspaceScreenContent({ slotKey, isFocused }: { slotKey: string; isFocused: boolean }) {
  const screen = useWorkspaceScreenState(isFocused);
  const { gate, focusedPane, layoutTabs, headerFields } = screen;
  const markdownPaths = useWorkspaceMarkdownPathOpener({
    isFocused,
    activeTabId: focusedPane.activeTabId,
  });
  // A single pane has no pane component to own the new-tab keys.
  useWorkspaceNewTabKeyboardAction({
    ownsKeyboardShortcuts: isFocused && screen.layoutMode === "single-pane",
    paneId: focusedPane.pane?.id,
  });
  return (
    <>
      <WorkspaceActions
        enabled={isFocused}
        focusedPane={focusedPane}
        isGitCheckout={headerFields.isGitCheckout}
        showWorkspaceSetup={screen.showWorkspaceSetup}
        openSetupTab={screen.openSetupTab}
      />
      <WorkspaceGate gate={gate} isFocused={isFocused} switchDestination={screen.switchDestination}>
        <WorkspaceShell
          slotKey={slotKey}
          screen={screen}
          isFocused={isFocused}
          onOpenMarkdownFile={markdownPaths.openPath}
        />
      </WorkspaceGate>
      {/* Last, so its effects run after the effects of everything it syncs for. */}
      <WorkspaceSync
        isFocused={isFocused}
        isPaneFocused={gate.isPaneRouteFocused}
        isContentMounted={gate.isContentMounted}
        visibleAgentIds={gate.visibleAgentIds}
        layoutTabs={layoutTabs}
        focusedPane={focusedPane}
        terminals={screen.terminals}
        agentVisibility={screen.agentVisibility}
        agentsHydrated={screen.agentsHydrated}
        branchName={headerFields.currentBranchName}
        markdownPathOpener={markdownPaths.opener}
      />
    </>
  );
}
