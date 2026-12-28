import type { AgentPermissionRequest } from "@getpaseo/protocol/agent-types";
import {
  areQuestionsAnswered,
  parseQuestionFormQuestions,
  questionShowsTextInput,
  type QuestionFormAnswer,
  type QuestionFormQuestion,
  type QuestionOtherTexts,
  type QuestionSelections,
} from "@getpaseo/protocol/question-form";

export interface SharedQuestionsState {
  permissions: AgentPermissionRequest[];
  online: boolean;
  expired: boolean;
  supported: boolean;
}

interface SharedQuestionsOptions {
  answerQuestion(requestId: string, answers: QuestionFormAnswer[]): Promise<void>;
}

interface QuestionField {
  fieldset: HTMLFieldSetElement;
  options: HTMLInputElement[];
  text: HTMLTextAreaElement | null;
}

interface PendingForm {
  signature: string;
  element: HTMLFormElement;
  fields: QuestionField[];
  questions: QuestionFormQuestion[];
  button: HTMLButtonElement;
  error: HTMLParagraphElement;
  status: HTMLParagraphElement;
  submitting: boolean;
  submitted: boolean;
}

let questionGroupId = 0;

function paragraph(text: string, className: string): HTMLParagraphElement {
  const node = document.createElement("p");
  node.textContent = text;
  node.className = className;
  return node;
}

function readAnswers(form: PendingForm): QuestionFormAnswer[] {
  return form.fields.map((field) => ({
    selectedOptions: field.options.flatMap((option, index) => (option.checked ? [index] : [])),
    text: field.text?.value ?? "",
  }));
}

function isAnswered(form: PendingForm): boolean {
  const selections: QuestionSelections = {};
  const texts: QuestionOtherTexts = {};
  for (const [index, answer] of readAnswers(form).entries()) {
    selections[index] = new Set(answer.selectedOptions);
    texts[index] = answer.text;
  }
  return areQuestionsAnswered(form.questions, selections, texts);
}

function createField(question: QuestionFormQuestion): QuestionField {
  const fieldset = document.createElement("fieldset");
  const legend = document.createElement("legend");
  legend.textContent = question.question;
  fieldset.appendChild(legend);
  if (question.multiSelect) fieldset.appendChild(paragraph("Select all that apply.", "meta"));
  const name = `shared-question-${++questionGroupId}`;
  const options = question.options.map((option) => {
    const label = document.createElement("label");
    label.className = "share-question-option";
    const input = document.createElement("input");
    input.type = question.multiSelect ? "checkbox" : "radio";
    input.name = name;
    const description = document.createElement("span");
    description.appendChild(document.createTextNode(option.label));
    if (option.description) description.appendChild(paragraph(option.description, "meta"));
    label.appendChild(input);
    label.appendChild(description);
    fieldset.appendChild(label);
    return input;
  });
  let text: HTMLTextAreaElement | null = null;
  if (questionShowsTextInput(question)) {
    const label = document.createElement("label");
    label.textContent = question.options.length ? "Other answer" : "Your answer";
    text = document.createElement("textarea");
    text.rows = 2;
    text.placeholder = question.placeholder ?? "Enter your answer…";
    text.setAttribute("aria-label", `${question.header}: ${label.textContent}`);
    label.appendChild(text);
    fieldset.appendChild(label);
    const answerInput = text;
    if (!question.multiSelect) {
      text.addEventListener("input", () => {
        if (answerInput.value.trim()) for (const option of options) option.checked = false;
      });
      for (const option of options)
        option.addEventListener("change", () => {
          answerInput.value = "";
        });
    }
  }
  return { fieldset, options, text };
}

export function mountSharedSessionQuestions(
  container: HTMLElement,
  options: SharedQuestionsOptions,
) {
  const notice = paragraph("", "meta");
  notice.setAttribute("role", "status");
  const formsContainer = document.createElement("div");
  container.replaceChildren(notice, formsContainer);
  const forms = new Map<string, PendingForm>();
  let current: SharedQuestionsState = {
    permissions: [],
    online: false,
    expired: false,
    supported: false,
  };
  let disposed = false;

  function updateForm(form: PendingForm) {
    const unavailable = !current.online || current.expired || !current.supported;
    const disabled = unavailable || form.submitting || form.submitted;
    for (const field of form.fields) field.fieldset.disabled = disabled;
    form.button.disabled = disabled || !isAnswered(form);
    if (form.submitting) form.button.textContent = "Submitting…";
    else if (form.submitted) form.button.textContent = "Submitted";
    else form.button.textContent = "Submit answers";
  }

  function createForm(
    request: AgentPermissionRequest,
    questions: QuestionFormQuestion[],
    signature: string,
  ) {
    const element = document.createElement("form");
    element.className = "share-question-form";
    element.dataset.requestId = request.id;
    element.appendChild(
      paragraph(request.title ?? "The AI has a question", "share-question-title"),
    );
    const fields = questions.map(createField);
    for (const field of fields) element.appendChild(field.fieldset);
    const error = paragraph("", "error");
    error.setAttribute("role", "alert");
    const status = paragraph("", "meta");
    status.setAttribute("role", "status");
    const button = document.createElement("button");
    button.type = "submit";
    element.appendChild(error);
    element.appendChild(status);
    element.appendChild(button);
    const form: PendingForm = {
      signature,
      element,
      fields,
      questions,
      button,
      error,
      status,
      submitting: false,
      submitted: false,
    };
    element.addEventListener("input", () => updateForm(form));
    element.addEventListener("change", () => updateForm(form));
    element.addEventListener("submit", async (event) => {
      event.preventDefault();
      if (form.button.disabled) return;
      const answers = readAnswers(form);
      form.submitting = true;
      form.error.textContent = "";
      updateForm(form);
      try {
        await options.answerQuestion(request.id, answers);
        if (disposed) return;
        form.submitted = true;
        form.status.textContent = "Answers submitted. The AI can continue.";
        notice.textContent = "Answers submitted. The AI can continue.";
        container.hidden = false;
      } catch (failure) {
        if (disposed) return;
        const message =
          failure instanceof Error ? failure.message : "Unable to submit answers. Try again.";
        form.error.textContent = message;
        if (!element.isConnected) {
          notice.textContent = message;
          container.hidden = false;
        }
      } finally {
        form.submitting = false;
        if (!disposed) updateForm(form);
      }
    });
    return form;
  }

  return {
    update(state: SharedQuestionsState) {
      if (disposed) return;
      current = state;
      const pending = state.permissions.filter((request) => request.kind === "question");
      const ids = new Set(pending.map((request) => request.id));
      for (const [id, form] of forms) {
        if (ids.has(id)) continue;
        if (!form.submitting && !form.submitted)
          notice.textContent =
            "This question has been handled on another page or is no longer pending.";
        form.element.remove();
        forms.delete(id);
      }
      for (const request of pending) {
        const signature = JSON.stringify(request.input);
        const previous = forms.get(request.id);
        if (previous?.signature === signature) continue;
        previous?.element.remove();
        forms.delete(request.id);
        const questions = parseQuestionFormQuestions(request.input);
        if (!questions) {
          notice.textContent = "This question format must be answered on the host.";
          continue;
        }
        const form = createForm(request, questions, signature);
        notice.textContent = "";
        forms.set(request.id, form);
        formsContainer.appendChild(form.element);
      }
      if (pending.length && !state.supported)
        notice.textContent = "Update the owner's Paseo host to answer questions through this link.";
      else if (pending.length && state.expired)
        notice.textContent = "Collaboration has expired. Answer on the host.";
      else if (pending.length && !state.online)
        notice.textContent = "Reconnect to submit your answers. Your selections have been kept.";
      for (const form of forms.values()) updateForm(form);
      container.hidden = !pending.length && !notice.textContent;
    },
    dispose() {
      disposed = true;
      forms.clear();
      container.replaceChildren();
    },
  };
}
