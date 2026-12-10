import React, { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ProjectStatusIndicator } from "./project-leading-visual";
import { titleInitial } from "@/utils/title-initial";

let root: Root;
let container: HTMLDivElement;

beforeEach(() => {
  vi.stubGlobal("React", React);
  container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
});

afterEach(() => {
  act(() => root.unmount());
  container.remove();
});

function renderAvatar(title: string, id: string, status: "running" | "done" = "running") {
  act(() =>
    root.render(
      <ProjectStatusIndicator
        displayName={title}
        initial={titleInitial(title)}
        projectViewKey={id}
        iconDataUri={null}
        statusBucket={status}
        backdrop="surfaceSidebar"
      />,
    ),
  );
  const letter = Array.from(container.querySelectorAll("div")).find(
    (element) => element.textContent === titleInitial(title) && element.childElementCount === 0,
  );
  if (!letter?.parentElement) throw new Error("Missing avatar letter");
  return getComputedStyle(letter.parentElement).backgroundColor;
}

it("keeps the workspace color after a rename and remount, with its running badge", () => {
  const original = renderAvatar("资质证书屏蔽", "workspace-1");
  expect(container.querySelector('[data-testid="project-status-badge"]')).not.toBeNull();
  expect(renderAvatar("风鸟生产排查", "workspace-1")).toBe(original);
  expect(container.textContent).toBe("风");
  expect(container.querySelector('[data-testid="project-status-badge"]')).not.toBeNull();
  act(() => root.render(null));
  expect(renderAvatar("strata维护", "workspace-1", "done")).toBe(original);
  expect(container.textContent).toBe("S");
  expect(container.querySelector('[data-testid="project-status-badge"]')).toBeNull();
});

it("gives workspaces in the same project independent colors", () => {
  const first = renderAvatar("资质证书屏蔽", "workspace-1");
  expect(renderAvatar("资质证书屏蔽", "workspace-2")).not.toBe(first);
});
