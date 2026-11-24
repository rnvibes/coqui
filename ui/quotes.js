/** An expression (`@(...)`) with its curly quotes straight, one character for one; any other text as it is. */
export const straightQuotes = (text) =>
  text.trimStart().startsWith('@(') ? text.replace(/[\u201c\u201d]/g, '"').replace(/[\u2018\u2019]/g, "'") : text;
