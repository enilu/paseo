const segmenter =
  typeof Intl.Segmenter === "function"
    ? new Intl.Segmenter(undefined, { granularity: "grapheme" })
    : null;

/** Keep emoji sequences intact on native runtimes without Intl.Segmenter. */
function firstCharacter(text: string): string {
  const characters = Array.from(text);
  let initial = characters[0] ?? "?";
  let index = 1;
  if (
    /\p{Regional_Indicator}/u.test(initial) &&
    /\p{Regional_Indicator}/u.test(characters[1] ?? "")
  ) {
    initial += characters[index++];
  }
  while (index < characters.length) {
    const character = characters[index]!;
    if (/[\p{Mark}\p{Emoji_Modifier}\u{E0020}-\u{E007F}]/u.test(character)) {
      initial += character;
      index++;
    } else if (character === "\u200d" && index + 1 < characters.length) {
      initial += character + characters[index + 1];
      index += 2;
    } else {
      break;
    }
  }
  return initial;
}

export function titleInitial(title: string): string {
  const text = title.trim().normalize("NFC");
  if (!text) return "?";
  const initial =
    segmenter?.segment(text)[Symbol.iterator]().next().value?.segment ?? firstCharacter(text);
  return /^[a-z]$/i.test(initial) ? initial.toUpperCase() : initial;
}
