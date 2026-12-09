import React, { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { JSDOM } from "jsdom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ShareSessionModal } from "./share-session-modal";

const createShare = vi.hoisted(() => vi.fn());
vi.mock("./create", () => ({ createAgentShare: createShare }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("@/components/adaptive-modal-sheet", () => ({
  AdaptiveModalSheet: ({ children }: { children: ReactNode }) => <div>{children}</div>,
}));
vi.mock("@/components/ui/button", () => ({
  Button: ({
    children,
    onPress,
    disabled,
    testID,
  }: {
    children: ReactNode;
    onPress(): void;
    disabled?: boolean;
    testID?: string;
  }) => (
    <button type="button" data-testid={testID} disabled={disabled} onClick={onPress}>
      {children}
    </button>
  ),
}));
vi.mock("@/components/ui/switch", () => ({ Switch: () => null }));
vi.mock("./share-link-modal", () => ({
  ShareLinkModal: ({ url }: { url: string }) => <div data-testid="created-link">{url}</div>,
}));
vi.mock("react-native-unistyles", () => ({
  StyleSheet: {
    create: (factory: (theme: object) => unknown) =>
      factory({
        colors: { foregroundMuted: "#666", foreground: "#111", destructive: "#900" },
        fontSize: { base: 14 },
        spacing: { 3: 12 },
      }),
  },
}));

let root: Root;
let container: HTMLElement;
const client = {
  fetchAgentTimeline: async () => {
    throw new Error("Not used by the UI adapter test");
  },
  createAgentShareAccess: async () => {
    throw new Error("Not used by the UI adapter test");
  },
};

beforeEach(() => {
  const dom = new JSDOM("<!doctype html><html><body></body></html>");
  vi.stubGlobal("React", React);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("window", dom.window);
  vi.stubGlobal("document", dom.window.document);
  vi.stubGlobal("HTMLElement", dom.window.HTMLElement);
  vi.stubGlobal("Node", dom.window.Node);
  vi.stubGlobal("navigator", dom.window.navigator);
  container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
  createShare.mockReset();
});

afterEach(() => {
  act(() => root.unmount());
  vi.unstubAllGlobals();
});

function onClose() {}

function render(shareBaseUrl: string | null) {
  act(() =>
    root.render(
      <ShareSessionModal
        agentId="test-agent"
        client={client}
        shareBaseUrl={shareBaseUrl}
        onClose={onClose}
      />,
    ),
  );
}

async function createLink() {
  const button = container.querySelector<HTMLButtonElement>('[data-testid="agent-share-create"]');
  expect(button).not.toBeNull();
  await act(async () => {
    button?.click();
  });
}

describe("share creation feedback", () => {
  it("does not render native errors that contain conversation data or access tokens", async () => {
    createShare.mockRejectedValue(
      new Error(
        '[encryptAsync] Cannot convert {"text":"private message","accessToken":"private-token"}',
      ),
    );
    render("https://host.test");
    await createLink();
    expect(container.textContent).toContain("agentPanel.share.failed");
    expect(container.textContent).not.toContain("private message");
    expect(container.textContent).not.toContain("private-token");
    expect(container.textContent).not.toContain("Cannot convert");
    expect(
      container.querySelector<HTMLButtonElement>('[data-testid="agent-share-create"]')?.disabled,
    ).toBe(false);
  });

  it("keeps the actionable missing-host-address message without creating a share", async () => {
    render(null);
    await createLink();
    expect(container.textContent).toContain("agentPanel.share.hostAddressRequired");
    expect(createShare).not.toHaveBeenCalled();
  });

  it("shows the generated link on success", async () => {
    const url = "https://host.test/share/test#key";
    createShare.mockResolvedValue(url);
    render("https://host.test");
    await createLink();
    expect(container.querySelector('[data-testid="created-link"]')?.textContent).toBe(url);
  });
});
