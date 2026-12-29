// Lê o texto do modelo e devolve pedaços com um tipo. Não cria HTML: quem monta a
// tela usa `textContent`.

const KEYWORDS = new Set(
  ("as async await break case catch class const continue crate def default defer do elif else enum except export extends " +
    "finally fn for from func function go if impl import in interface is lambda let loop match mod move mut new not or and " +
    "package pass pub raise range return select self static struct super switch throw trait try type unsafe use var where " +
    "while with yield true false null none None True False undefined nil this void int float bool string str").split(" "),
);
const HASH_COMMENTS = new Set(["py", "python", "sh", "bash", "toml", "yaml", "yml", "rb", "makefile"]);
const MARKUP = new Set(["html", "xml", "svg"]);
const PLAIN = new Set(["", "text", "txt", "md", "markdown", "csv", "log"]);

const STRING = String.raw`"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n]){2,}'|'(?:\\.|[^'\\\n])?'|` + "`(?:\\\\.|[^`\\\\])*`";
const NUMBER = String.raw`\b\d[\w.]*`;
const WORD = String.raw`[\p{L}_$][\p{L}\p{N}_$]*!?`;

function pattern(comment) {
  return new RegExp(`(?<comment>${comment})|(?<string>${STRING})|(?<number>${NUMBER})|(?<word>${WORD})`, "gu");
}

const C_LIKE = pattern(String.raw`\/\/[^\n]*|\/\*[\s\S]*?(?:\*\/|$)`);
const HASH = pattern(String.raw`#[^\n]*`);
const TAGS = /(?<comment><!--[\s\S]*?(?:-->|$))|(?<keyword><\/?[\w-]+|\/?>)|(?<string>"[^"\n]*"|'[^'\n]*')/gu;

/** Extensão de um caminho, para escolher as cores. */
export function languageOf(path) {
  return /\.([a-z0-9]+)$/i.exec(path)?.[1].toLowerCase() ?? "";
}

/** `[tipo, texto]`, na ordem. Junto, o texto é sempre igual ao de entrada. */
export function highlight(code, language) {
  if (PLAIN.has(language)) return [["", code]];
  const rule = MARKUP.has(language) ? TAGS : HASH_COMMENTS.has(language) ? HASH : C_LIKE;
  const pieces = [];
  let end = 0;
  for (const match of code.matchAll(rule)) {
    let kind = Object.keys(match.groups).find((name) => match.groups[name] !== undefined);
    if (kind === "word") {
      const called = code[match.index + match[0].length] === "(";
      // `from` é palavra do Python e função no Rust.
      if (KEYWORDS.has(match[0]) && !(called && match[0] === "from")) kind = "keyword";
      else if (match[0].endsWith("!") || called) kind = "call";
      else continue;
    }
    if (match.index > end) pieces.push(["", code.slice(end, match.index)]);
    pieces.push([kind, match[0]]);
    end = match.index + match[0].length;
  }
  if (end < code.length) pieces.push(["", code.slice(end)]);
  return pieces;
}

/** Trechos de uma linha: `código`, **forte** e texto. */
export function inline(text) {
  const pieces = [];
  let end = 0;
  for (const match of text.matchAll(/`([^`\n]+)`|\*\*([^*\n]+)\*\*/g)) {
    if (match.index > end) pieces.push(["", text.slice(end, match.index)]);
    pieces.push(match[1] === undefined ? ["strong", match[2]] : ["code", match[1]]);
    end = match.index + match[0].length;
  }
  if (end < text.length) pieces.push(["", text.slice(end)]);
  return pieces;
}

/** Blocos da resposta. Um bloco de código ainda aberto já conta como código. */
export function blocks(text) {
  const found = [];
  let code = null;
  const last = () => found[found.length - 1];
  for (const line of text.split("\n")) {
    const fence = /^\s*```\s*([\w+-]*)/.exec(line);
    if (code) {
      if (fence) code = null;
      else code.lines.push(line);
      continue;
    }
    if (fence) {
      code = { type: "code", language: fence[1].toLowerCase(), lines: [] };
      found.push(code);
      continue;
    }
    const title = /^#{1,6}\s+(.+)/.exec(line);
    const item = /^\s*(?:([-*•])|\d+[.)])\s+(.+)/.exec(line);
    if (title) found.push({ type: "title", lines: [title[1]] });
    else if (item) {
      const type = item[1] ? "list" : "steps";
      if (last()?.type === type) last().lines.push(item[2]);
      else found.push({ type, lines: [item[2]] });
    } else if (!line.trim()) found.push({ type: "gap", lines: [] });
    else if (last()?.type === "text") last().lines.push(line);
    else found.push({ type: "text", lines: [line] });
  }
  return found.filter((block) => block.type !== "gap");
}

/** O campo de texto de um JSON que ainda está chegando, ou `null`. */
export function partialField(json, name) {
  const start = new RegExp(`"${name}"\\s*:\\s*"`).exec(json);
  if (!start) return null;
  const rest = json.slice(start.index + start[0].length);
  const text = /^(?:[^"\\]|\\u[0-9a-fA-F]{4}|\\[^u])*/.exec(rest)[0];
  try {
    return JSON.parse(`"${text.replace(/[\u0000-\u001f]/g, " ")}"`);
  } catch {
    return null;
  }
}

/** Segundos como a pessoa fala: `8 s`, `1 min 5 s`. */
export function duration(seconds) {
  const whole = Math.max(1, Math.round(seconds));
  return whole < 60 ? `${whole} s` : `${Math.floor(whole / 60)} min ${whole % 60} s`;
}

/** Há quanto tempo, a partir de uma data ISO. */
export function ago(date, now) {
  const minutes = Math.floor((now - Date.parse(date)) / 60_000);
  if (minutes < 1) return "agora há pouco";
  if (minutes < 60) return `há ${minutes} min`;
  if (minutes < 1440) return `há ${Math.floor(minutes / 60)} h`;
  const days = Math.floor(minutes / 1440);
  return days === 1 ? "ontem" : `há ${days} dias`;
}

/** As linhas de um diff, cada uma com o que ela é: entra, sai, título ou igual. */
export function diffLines(diff) {
  const kinds = { "+": "plus", "-": "minus", "@": "where" };
  return diff.replace(/\n$/, "").split("\n").map((line) => [kinds[line[0]] ?? "same", line]);
}
