import { i18n } from "@/i18n/i18next";
import { describe, expect, it, vi } from "vitest";
import { titleInitial } from "@/utils/title-initial";
import {
  resolveSidebarWorkspaceAccessibilityLabel,
  resolveSidebarWorkspacePrimaryLabel,
} from "@/components/sidebar/sidebar-workspace-title";

describe("sidebar title initials", () => {
  it.each([
    ["  资质证书屏蔽", "资"],
    ["strata维护", "S"],
    ["7054715400税小盾", "7"],
    ["🧑🏽‍💻 Review", "🧑🏽‍💻"],
    ["🇨🇳 发布", "🇨🇳"],
    ["1️⃣ Task", "1️⃣"],
    ["e\u0301clair", "é"],
    ["ßeta", "ß"],
    [" \n\t", "?"],
  ])("shows the first visible character of %j", (title, expected) => {
    expect(titleInitial(title)).toBe(expected);
  });

  it("keeps emoji intact on native runtimes without Intl.Segmenter", async () => {
    const descriptor = Object.getOwnPropertyDescriptor(Intl, "Segmenter")!;
    Object.defineProperty(Intl, "Segmenter", { value: undefined, configurable: true });
    vi.resetModules();
    try {
      const { titleInitial: nativeInitial } = await import("@/utils/title-initial");
      expect(nativeInitial("🧑🏽‍💻 Review")).toBe("🧑🏽‍💻");
      expect(nativeInitial("🇨🇳 发布")).toBe("🇨🇳");
      expect(nativeInitial("1️⃣ Task")).toBe("1️⃣");
      expect(nativeInitial("e\u0301clair")).toBe("é");
    } finally {
      Object.defineProperty(Intl, "Segmenter", descriptor);
      vi.resetModules();
    }
  });
});

describe("resolveSidebarWorkspacePrimaryLabel", () => {
  it("uses the workspace name in title mode", () => {
    const label = resolveSidebarWorkspacePrimaryLabel({
      workspace: { name: "Investigate search", currentBranch: "fix/search" },
      workspaceTitleSource: "title",
    });

    expect(label).toBe("Investigate search");
  });

  it("uses the branch name in branch mode", () => {
    const label = resolveSidebarWorkspacePrimaryLabel({
      workspace: { name: "Investigate search", currentBranch: "fix/search" },
      workspaceTitleSource: "branch",
    });

    expect(label).toBe("fix/search");
  });

  it("falls back to the workspace name in branch mode without a branch", () => {
    const label = resolveSidebarWorkspacePrimaryLabel({
      workspace: { name: "Local folder", currentBranch: null },
      workspaceTitleSource: "branch",
    });

    expect(label).toBe("Local folder");
  });
});

describe("resolveSidebarWorkspaceAccessibilityLabel", () => {
  it("includes the visible host badge with the workspace title", () => {
    const label = resolveSidebarWorkspaceAccessibilityLabel({
      workspace: { name: "Investigate search", currentBranch: "fix/search", statusBucket: "done" },
      workspaceTitleSource: "title",
      hostBadgeLabel: "Build host",
      t: i18n.t,
    });

    expect(label).toBe("Investigate search, Build host");
  });

  it("owns every visual row contributor in one accessible label", () => {
    const label = resolveSidebarWorkspaceAccessibilityLabel({
      workspace: {
        name: "Investigate search",
        currentBranch: "fix/search",
        statusBucket: "running",
      },
      workspaceTitleSource: "branch",
      leadingProjectName: "Search project",
      hostBadgeLabel: "Build host",
      pullRequestLabel: "Pull request 42",
      serviceLabel: "Service web running",
      t: i18n.t,
    });

    expect(label).toBe(
      "Search project, fix/search, Build host, Pull request 42, Service web running, Working",
    );
  });

  it("omits the idle status from the workspace label", () => {
    const label = resolveSidebarWorkspaceAccessibilityLabel({
      workspace: { name: "Investigate search", currentBranch: "fix/search", statusBucket: "done" },
      workspaceTitleSource: "title",
      leadingProjectName: "Search project",
      hostBadgeLabel: "Build host",
      t: i18n.t,
    });

    expect(label).toBe("Search project, Investigate search, Build host");
  });
});
