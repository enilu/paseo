import { z } from "zod";
import type {
  AgentPermissionRequest,
  AgentPermissionResponse,
} from "@getpaseo/protocol/agent-types";
import {
  areQuestionsAnswered,
  buildQuestionFormAnswers,
  parseQuestionFormQuestions,
  questionShowsTextInput,
  type QuestionOtherTexts,
  type QuestionSelections,
} from "@getpaseo/protocol/question-form";

const SharedQuestionResponseSchema = z
  .object({
    behavior: z.literal("allow"),
    updatedInput: z
      .object({
        questionAnswers: z.array(
          z
            .object({
              selectedOptions: z.array(z.number().int().nonnegative()),
              text: z.string(),
            })
            .strict(),
        ),
      })
      .strict(),
  })
  .strict();

export class SharedQuestionError extends Error {
  readonly code = "invalid_shared_question_answer";
}

export function prepareSharedQuestionResponse(
  request: AgentPermissionRequest | undefined,
  response: AgentPermissionResponse,
): AgentPermissionResponse {
  if (!request)
    throw new SharedQuestionError(
      "This question has already been answered or is no longer available.",
    );
  if (request.kind !== "question")
    throw new SharedQuestionError("Execution permissions must be approved by the host owner.");
  const questions = parseQuestionFormQuestions(request.input);
  if (!questions)
    throw new SharedQuestionError("This question format must be answered on the host.");
  const headers = new Set(questions.map((question) => question.header));
  if (headers.size !== questions.length)
    throw new SharedQuestionError("This question format must be answered on the host.");
  const parsed = SharedQuestionResponseSchema.safeParse(response);
  if (!parsed.success)
    throw new SharedQuestionError("Invalid question answer. Reload the question and try again.");
  const answers = parsed.data.updatedInput.questionAnswers;
  if (answers.length !== questions.length)
    throw new SharedQuestionError("Answer every question before submitting.");
  const selections: QuestionSelections = {};
  const texts: QuestionOtherTexts = {};
  for (const [index, question] of questions.entries()) {
    const answer = answers[index];
    const selected = new Set(answer.selectedOptions);
    const duplicateSelection = selected.size !== answer.selectedOptions.length;
    const invalidSelection = answer.selectedOptions.some(
      (option) => option >= question.options.length,
    );
    const tooManySelected = !question.multiSelect && selected.size > 1;
    if (duplicateSelection || invalidSelection || tooManySelected)
      throw new SharedQuestionError("Invalid question selection.");
    if (answer.text.trim() && !questionShowsTextInput(question))
      throw new SharedQuestionError("Custom answers are not allowed for this question.");
    selections[index] = selected;
    texts[index] = answer.text;
  }
  if (!areQuestionsAnswered(questions, selections, texts))
    throw new SharedQuestionError("Answer every question before submitting.");
  return {
    behavior: "allow",
    updatedInput: {
      ...request.input,
      answers: buildQuestionFormAnswers(questions, selections, texts),
    },
  };
}
