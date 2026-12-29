import assert from "node:assert/strict";
import { test } from "node:test";
import { ago, blocks, diffLines, duration, highlight, inline, languageOf, partialField } from "../ui/text.js";

const joined = (pieces) => pieces.map(([, text]) => text).join("");
const kinds = (code, language) => Object.fromEntries(highlight(code, language).filter(([kind]) => kind).map(([kind, text]) => [text, kind]));

test("as cores nunca mudam o texto", () => {
  for (const code of ["fn a() { // x\n  \"oi\" }", "'", "\"aberta\n`", "/* sem fim", "<!-- a", "é = 'ç' # b", "&'a str"]) {
    for (const language of ["rs", "py", "html", "js", "", "desconhecida"]) assert.equal(joined(highlight(code, language)), code);
  }
});

test("reconhece as partes do código", () => {
  assert.deepEqual(kinds("let n = soma(1); // fim", "rs"), { let: "keyword", soma: "call", 1: "number", "// fim": "comment" });
  assert.equal(kinds("x = 1 # nota", "py")["# nota"], "comment");
  assert.equal(kinds("#[test]", "rs")["#[test]"], undefined);
  assert.equal(kinds("<p class=\"a\">", "html")["<p"], "keyword");
});

test("separa a resposta em blocos", () => {
  const found = blocks("# Oi\ntexto\nmais\n\n- um\n- dois\n1. a\n```rs\nfn a() {}\n\n```\nfim");
  assert.deepEqual(found.map((block) => block.type), ["title", "text", "list", "steps", "code", "text"]);
  assert.deepEqual(found[4], { type: "code", language: "rs", lines: ["fn a() {}", ""] });
  assert.equal(blocks("```js\nlet a")[0].type, "code");
  assert.deepEqual(inline("rode `cargo test` **já**"), [["", "rode "], ["code", "cargo test"], ["", " "], ["strong", "já"]]);
  assert.deepEqual(inline("2 ** 3 e `aberto"), [["", "2 ** 3 e `aberto"]]);
});

test("mostra um arquivo que ainda está chegando", () => {
  const whole = JSON.stringify({ path: "a.py", content: "print(\"é\")\n\tx = '\\'\n😀" });
  assert.equal(partialField(whole, "content"), "print(\"é\")\n\tx = '\\'\n😀");
  for (let end = 0; end < whole.length; end += 1) partialField(whole.slice(0, end), "content");
  assert.equal(partialField("{\"content\": \"a\\", "content"), "a");
  assert.equal(partialField("{\"content\": \"a\\u00", "content"), "a");
  assert.equal(partialField("{\"path\": \"a", "content"), null);
  assert.equal(languageOf("src/lib.RS"), "rs");
  assert.equal(languageOf("Makefile"), "");
});

test("mostra o tempo em palavras curtas", () => {
  assert.deepEqual([0.2, 8.4, 59.6, 65, 600].map(duration), ["1 s", "8 s", "1 min 0 s", "1 min 5 s", "10 min 0 s"]);
});

test("diz há quanto tempo foi a conversa", () => {
  const now = Date.parse("2026-12-29T12:00:00.000Z");
  const said = ["2026-12-29T11:59:40.000Z", "2026-12-29T11:15:00.000Z", "2026-12-29T07:00:00.000Z", "2026-12-28T10:00:00.000Z", "2026-12-20T12:00:00.000Z"];
  assert.deepEqual(said.map((date) => ago(date, now)), ["agora há pouco", "há 45 min", "há 5 h", "ontem", "há 9 dias"]);
});

test("separa o que entra e o que sai em um diff", () => {
  const lines = diffLines("@@ -1 +1,2 @@\n igual\n-saiu\n+entrou\n+\n");
  assert.deepEqual(lines, [["where", "@@ -1 +1,2 @@"], ["same", " igual"], ["minus", "-saiu"], ["plus", "+entrou"], ["plus", "+"]]);
  assert.deepEqual(diffLines("(arquivo binário)"), [["same", "(arquivo binário)"]]);
});
