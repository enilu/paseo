// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AgentPermissionRequest } from "@getpaseo/protocol/agent-types";
import type { QuestionFormAnswer } from "@getpaseo/protocol/question-form";
import { mountSharedSessionQuestions, type SharedQuestionsState } from "./shared-session-questions";

const request: AgentPermissionRequest = {
  id: "question-1",
  provider: "codex",
  name: "request_user_input",
  kind: "question",
  input: {
    questions: [
      {
        header: "Color",
        question: "Which color?",
        options: [{ label: "Red" }, { label: "Blue" }],
        allowOther: true,
      },
      {
        header: "Fruit",
        question: "Which fruit?",
        options: [{ label: "Apple" }, { label: "Pear" }],
        multiSelect: true,
        allowOther: true,
      },
    ],
  },
};
const online: SharedQuestionsState = {
  permissions: [request],
  online: true,
  expired: false,
  supported: true,
};
const disposals: Array<() => void> = [];
afterEach(() => {
  for (const dispose of disposals.splice(0)) dispose();
  document.body.replaceChildren();
});

function mount(answerQuestion: (id: string, answers: QuestionFormAnswer[]) => Promise<void>) {
  const container = document.createElement("div");
  document.body.appendChild(container);
  const controller = mountSharedSessionQuestions(container, { answerQuestion });
  disposals.push(() => controller.dispose());
  controller.update(online);
  const inputs = container.querySelectorAll("input");
  const texts = container.querySelectorAll("textarea");
  const button = container.querySelector("button");
  const form = container.querySelector("form");
  if (!button || !form) throw new Error("Missing question form");
  return { container, controller, inputs, texts, button, form };
}

function choose(input: HTMLInputElement) {
  input.checked = true;
  input.dispatchEvent(new Event("change", { bubbles: true }));
}

function enter(input: HTMLTextAreaElement, value: string) {
  input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

describe("shared session question forms", () => {
  it("submits single, multi-select and custom answers, preserving drafts across polls", async () => {
    const calls: QuestionFormAnswer[][] = [];
    const view = mount(async (_id, answers) => {
      calls.push(answers);
    });
    expect(view.button.disabled).toBe(true);
    choose(view.inputs[1]);
    choose(view.inputs[2]);
    choose(view.inputs[3]);
    enter(view.texts[1], "Banana");
    view.controller.update({ ...online, permissions: [structuredClone(request)] });
    expect(view.container.querySelector("form")).toBe(view.form);
    expect(view.texts[1].value).toBe("Banana");
    view.form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await vi.waitFor(() => expect(view.button.textContent).toBe("Submitted"));
    expect(calls).toEqual([
      [
        { selectedOptions: [1], text: "" },
        { selectedOptions: [0, 1], text: "Banana" },
      ],
    ]);
    expect(view.container.textContent).toContain("Answers submitted. The AI can continue.");
    view.controller.update({ ...online, permissions: [] });
    expect(view.container.querySelector("form")).toBeNull();
    expect(view.container.textContent).toContain("Answers submitted. The AI can continue.");
  });

  it("replaces a single choice with custom text and supports visible failure and retry", async () => {
    let calls = 0;
    const view = mount(async () => {
      if (++calls === 1) throw new Error("Connection lost. Try again.");
    });
    choose(view.inputs[0]);
    enter(view.texts[0], "Green");
    choose(view.inputs[2]);
    expect(view.inputs[0].checked).toBe(false);
    view.form.dispatchEvent(new Event("submit", { cancelable: true }));
    await vi.waitFor(() =>
      expect(view.container.querySelector('[role="alert"]')?.textContent).toBe(
        "Connection lost. Try again.",
      ),
    );
    view.controller.update(online);
    expect(view.container.querySelector('[role="alert"]')?.textContent).toBe(
      "Connection lost. Try again.",
    );
    expect(view.texts[0].value).toBe("Green");
    expect(view.button.disabled).toBe(false);
    view.form.dispatchEvent(new Event("submit", { cancelable: true }));
    await vi.waitFor(() => expect(view.button.textContent).toBe("Submitted"));
    expect(calls).toBe(2);
  });

  it("disables disconnected, expired and unsupported submissions without losing answers", () => {
    const view = mount(async () => {});
    choose(view.inputs[0]);
    choose(view.inputs[2]);
    view.controller.update({ ...online, online: false });
    expect(view.button.disabled).toBe(true);
    expect(view.container.textContent).toContain("Your selections have been kept");
    view.controller.update({ ...online, expired: true });
    expect(view.button.disabled).toBe(true);
    view.controller.update({ ...online, supported: false });
    expect(view.container.textContent).toContain("Update the owner's Paseo host");
    view.controller.update(online);
    expect(view.inputs[0].checked).toBe(true);
    expect(view.button.disabled).toBe(false);
  });

  it("removes questions answered elsewhere and never renders execution approval controls", () => {
    const view = mount(async () => {});
    view.controller.update({
      ...online,
      permissions: [
        { ...request, id: "tool-1", kind: "tool" },
        { ...request, id: "plan-1", kind: "plan" },
      ],
    });
    expect(view.container.querySelectorAll("form").length).toBe(0);
    expect(view.container.textContent).toContain("handled on another page");
  });

  it("prevents duplicate submissions while an answer is pending", async () => {
    let complete = () => {};
    let calls = 0;
    const view = mount(() => {
      calls++;
      return new Promise<void>((resolve) => {
        complete = resolve;
      });
    });
    choose(view.inputs[0]);
    choose(view.inputs[2]);
    view.form.dispatchEvent(new Event("submit", { cancelable: true }));
    view.form.dispatchEvent(new Event("submit", { cancelable: true }));
    expect(view.button.disabled).toBe(true);
    expect(view.button.textContent).toBe("Submitting…");
    expect(calls).toBe(1);
    view.controller.update({ ...online, permissions: [] });
    expect(view.container.hidden).toBe(true);
    complete();
    await vi.waitFor(() => expect(view.button.textContent).toBe("Submitted"));
    expect(view.container.hidden).toBe(false);
    expect(view.container.textContent).toContain("Answers submitted");
  });
});
