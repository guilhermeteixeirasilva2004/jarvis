import { ago, blocks, diffLines, duration, highlight, inline, languageOf, partialField } from "./text.js";

// A tela só mostra e responde. Todo texto entra por `textContent`: o que vem do
// modelo, de arquivos e de programas nunca vira HTML.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const { open: chooseFolder } = window.__TAURI__.dialog;

const VERSION = 1;
// Um clique que já estava a caminho não pode aprovar a pergunta que apareceu.
const ANSWER_DELAY = 500;
const LAST_PROJECT = "ultimo-projeto";
const THEME = "tema";
const PANEL = "conversas-abertas";
const THEMES = { "": "Tema do sistema", light: "Tema claro", dark: "Tema escuro" };
const IDEAS = ["Me explica como este projeto funciona", "Roda os testes e corrige o que falhar", "Procura problemas no código e me conta"];
const STATUS = { ok: "feito", denied: "recusada", error: "deu erro", rejected: "não executada" };

const $ = (id) => document.getElementById(id);
const talk = $("talk");
const state = { project: null, folder: null, session: null, opening: null, working: false, started: false, connected: false, answer: null, tool: null, waiting: null, speed: null };

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

// Só acompanha o fim se a pessoa já estava lá.
function add(node, parent = talk) {
  const follow = talk.scrollHeight - talk.scrollTop - talk.clientHeight < 90;
  parent.append(node);
  if (follow) talk.scrollTop = talk.scrollHeight;
  return node;
}

function send(message) {
  return invoke("send", { message }).catch((error) => note(String(error), "error"));
}

const note = (text, kind = "") => add(element("p", `note ${kind}`, text));

// O núcleo diz, sem palavras, o que o Nexus está fazendo.
function mood(name) {
  document.body.dataset.mood = name;
}

function painted(pieces) {
  return pieces.map(([kind, text]) => (kind ? element("span", `c-${kind}`, text) : document.createTextNode(text)));
}

const paint = (node, code, language) => node.replaceChildren(...painted(highlight(code, language)));

function copyButton(label, text) {
  const button = element("button", "copy", label);
  button.type = "button";
  button.onclick = async () => {
    try {
      await navigator.clipboard.writeText(text());
      button.textContent = "Copiado";
    } catch {
      button.textContent = "Não deu para copiar";
    }
    setTimeout(() => { button.textContent = label; }, 1500);
  };
  return button;
}

function codeBox(pre, text) {
  const box = element("div", "code");
  box.append(pre, copyButton("Copiar", text));
  return box;
}

// Junta as mudanças: o modelo escreve mais rápido do que a tela precisa redesenhar.
function soon(owner, draw) {
  if (owner.waiting) return;
  owner.waiting = true;
  requestAnimationFrame(() => {
    owner.waiting = false;
    const follow = talk.scrollHeight - talk.scrollTop - talk.clientHeight < 90;
    draw();
    if (follow) talk.scrollTop = talk.scrollHeight;
  });
}

function refresh() {
  if (!state.connected) mood("off");
  else if (!state.working) mood("idle");
  $("ideas").hidden = !state.connected || state.project === null;
  const ready = state.connected && state.project !== null;
  $("request").disabled = !ready;
  $("submit").disabled = !ready || state.working;
  $("submit").hidden = state.working;
  $("cancel").hidden = !state.working;
  // Antes disso ainda não há tarefa para cancelar.
  $("cancel").disabled = !state.started;
  $("undo").disabled = !ready || state.working;
  $("project").disabled = !state.connected || state.working;
  $("show-sessions").disabled = !ready;
  $("sessions").hidden = !ready || localStorage.getItem(PANEL) !== "sim";
  $("show-sessions").setAttribute("aria-expanded", String(!$("sessions").hidden));
  for (const button of $("sessions").querySelectorAll("button")) button.disabled = state.working;
}

function showEmpty(title, text, action, run) {
  $("empty").hidden = false;
  $("empty-title").textContent = title;
  $("empty-text").textContent = text;
  $("empty-action").hidden = !action;
  $("empty-action").textContent = action ?? "";
  $("empty-action").onclick = run ?? null;
}

async function connect() {
  showEmpty("Ligando o Nexus…", "Estou carregando o modelo na placa de vídeo. Costuma levar menos de um minuto.");
  try {
    await invoke("connect");
  } catch (error) {
    showEmpty("O Nexus não ligou", String(error), "Tentar de novo", connect);
  }
}

function openProject(project, session = null) {
  state.opening = project;
  send({ type: "open", project, session });
}

function sessionButton({ id, title, last_used: used }) {
  const button = element("button", id === state.session ? "current" : "");
  button.type = "button";
  button.disabled = state.working;
  if (id === state.session) button.setAttribute("aria-current", "true");
  button.append(element("span", "", title), element("small", "", ago(used, Date.now())));
  button.onclick = () => { if (id !== state.session) openProject(state.folder, id); };
  const row = element("div", "row");
  row.append(button, deleteButton(id, title));
  return row;
}

// Apagar pede dois cliques, porque não tem volta.
function deleteButton(id, title) {
  const button = element("button", "delete", "×");
  const name = `Apagar a conversa: ${title}`;
  button.type = "button";
  button.disabled = state.working;
  const calm = () => {
    button.textContent = "×";
    button.classList.remove("sure");
    button.title = name;
    button.setAttribute("aria-label", name);
  };
  calm();
  button.onblur = calm;
  button.onclick = () => {
    if (button.classList.contains("sure")) {
      send({ type: "delete_session", session: id });
      return;
    }
    button.classList.add("sure");
    button.textContent = "Apagar?";
    button.setAttribute("aria-label", `Confirmar: ${name}`);
  };
  return button;
}

const lessons = new Map();
let saving = null;

function rating({ task, helped = null, guess = null }) {
  const box = element("div", "rating");
  box.append(element("span", "", "Isso serviu?"));
  const choices = [[true, "Serviu"], [false, "Não serviu"]].map(([value, label]) => {
    const button = element("button", "", label);
    button.type = "button";
    button.setAttribute("aria-pressed", String(helped === value));
    button.onclick = () => {
      if (button.getAttribute("aria-pressed") === "true") return;
      for (const other of choices) other.setAttribute("aria-pressed", String(other === button));
      hint.remove();
      lessons.get(task)?.node.remove();
      const node = element("p", "note pulse", "Vendo se há uma lição para guardar…");
      box.after(node);
      lessons.set(task, { node, helped: value });
      send({ type: "rate", task, helped: value });
    };
    return button;
  });
  const hint = element("span", "guess", helped === null && guess !== null ? `Meu palpite: ${guess ? "serviu" : "não serviu"}` : "");
  box.append(...choices, hint);
  return box;
}

// Se não serviu, quem sabe o motivo é a pessoa: o campo aparece mesmo vazio.
function lessonCard({ node, helped }, text) {
  if (text === null && helped) return node.remove();
  const card = element("section", "lesson");
  const box = element("textarea");
  box.rows = 2;
  box.maxLength = 500;
  box.value = text ?? "";
  box.placeholder = "Por exemplo: prefiro que ele pergunte antes de criar arquivos";
  const title = element("h2", "", helped ? "Guardar esta lição?" : "O que ele deve fazer diferente?");
  box.setAttribute("aria-label", title.textContent);
  const buttons = element("div", "buttons");
  const yes = element("button", "primary", "Guardar");
  const no = element("button", "", "Agora não");
  yes.type = no.type = "button";
  yes.onclick = () => {
    if (!box.value.trim()) return box.focus();
    saving = card;
    send({ type: "save_lesson", text: box.value });
  };
  no.onclick = () => card.remove();
  buttons.append(yes, no);
  card.append(title, element("p", "note", "Vale para as próximas conversas deste projeto. Você pode mudar o texto."), box, buttons);
  node.replaceWith(card);
}

/** O caminho vira um botão que abre o arquivo no programa padrão. */
function fileLink(path) {
  const button = element("button", "file", path);
  button.type = "button";
  button.title = "Abrir o arquivo";
  button.onclick = (event) => {
    // Dentro do título, o clique também abriria os detalhes.
    event.preventDefault();
    invoke("open_file", { project: state.folder, path }).catch((error) => note(String(error), "error"));
  };
  return button;
}

async function pickProject() {
  const project = await chooseFolder({ directory: true, title: "Escolha a pasta do projeto" });
  if (project) openProject(project);
}

function clearTalk() {
  for (const node of [...talk.children]) if (node.id !== "empty") node.remove();
}

// ---- Passos ----

function endWaiting() {
  state.waiting?.remove();
  state.waiting = null;
}

function toolTitle({ tool, arguments: args = {} }) {
  if (tool === "run_command") return ["Rodar", [args.program, ...(args.args ?? [])].join(" ")];
  const external = /^mcp__([a-z0-9]+)__(.+)$/.exec(tool);
  if (external) return [`Usar ${external[1]}`, external[2]];
  const names = { write_file: "Escrever", edit_file: "Editar", read_file: "Ler", list_files: "Listar", search: "Procurar", search_text: "Procurar", remember: "Anotar" };
  return [names[tool] ?? tool, String(args.path ?? args.query ?? args.pattern ?? args.text ?? "")];
}

function lines(text, className, language) {
  return text.split("\n").map((line) => {
    const node = element("span", className);
    node.append(...painted(highlight(line || " ", language)));
    return node;
  });
}

// Enquanto o modelo escreve, mostra o arquivo, e não o JSON.
function showWriting(step) {
  const path = partialField(step.text, "path");
  const code = partialField(step.text, "content") ?? partialField(step.text, "new");
  if (path === null || code === null) {
    step.body.textContent = "";
    return;
  }
  step.title.replaceChildren(element("b", "", "Escrevendo"), ` ${path}`);
  step.node.open = true;
  paint(step.body, code, languageOf(path));
  step.body.scrollTop = step.body.scrollHeight;
}

function showTool(step) {
  let call;
  try {
    // Chega como `nome {argumentos}`, aos pedaços.
    const start = step.text.indexOf("{");
    call = { tool: step.text.slice(0, start).trim(), arguments: JSON.parse(step.text.slice(start)) };
  } catch {
    return;
  }
  const [verb, target] = toolTitle(call);
  const isFile = ["read_file", "write_file", "edit_file"].includes(call.tool);
  step.title.replaceChildren(element("b", "", verb), " ", isFile ? fileLink(target) : target);
  const { old, new: added } = call.arguments;
  if (call.tool === "edit_file" && typeof added === "string") {
    const language = languageOf(String(call.arguments.path));
    step.body.replaceChildren(...lines(typeof old === "string" ? old : "", "old", language), ...lines(added, "new", language));
    if (!old) step.body.querySelector(".old")?.remove();
    step.node.open = true;
    step.edited = true;
  } else if (call.tool === "write_file" && typeof call.arguments.content === "string") {
    paint(step.body, call.arguments.content, languageOf(String(call.arguments.path)));
    step.node.open = true;
    step.body.scrollTop = 0;
    step.edited = true;
  } else {
    // O título já diz o que é; os argumentos exatos ficam ao abrir.
    step.body.textContent = JSON.stringify(call.arguments, null, 2);
    step.node.open = false;
  }
}

function startTool() {
  const node = element("details", "step");
  const summary = element("summary");
  const title = element("span", "", "Preparando uma ação");
  const status = element("span", "status", " …");
  summary.append(title, status);
  const body = element("pre");
  node.append(summary, body);
  add(node);
  return { node, title, status, body, text: "" };
}

// ---- Permissão ----

let question = null;

/** Um arquivo do commit, com as linhas que saem e as que entram. */
function changedFile(file, open) {
  const box = element("details", "file");
  box.open = open;
  const title = element("summary", "", file.path);
  title.append(element("span", "plus", ` +${file.added}`), element("span", "minus", ` −${file.removed}`));
  const lines = element("pre");
  for (const [kind, text] of diffLines(file.diff)) lines.append(element("span", kind, `${text}\n`));
  box.append(title, lines);
  return box;
}

function askPermission(event) {
  const box = element("section", "permission");
  box.setAttribute("role", "alertdialog");
  box.setAttribute("aria-label", "O Nexus pede permissão");
  box.append(element("h2", "", "O Nexus pede permissão"), element("p", "", `Nível ${event.risk}: ${event.why}.`));
  const effects = element("ul");
  for (const effect of event.effects) effects.append(element("li", "", effect));
  const files = element("div", "files");
  for (const file of event.files) files.append(changedFile(file, event.files.length === 1));
  const details = element("details", "step");
  details.append(element("summary", "", `Ação exata (${event.tool})`), element("pre", "", event.arguments));
  const buttons = element("div", "buttons");
  const choices = [["yes", "Permitir desta vez"], ["no", "Recusar"], ["stop", "Recusar e parar a tarefa"]];
  for (const [answer, label] of choices) {
    const button = element("button", "", label);
    button.type = "button";
    button.disabled = true;
    button.onclick = () => {
      for (const other of buttons.children) other.disabled = true;
      question.chosen = label;
      send({ type: "decide", id: event.id, answer });
    };
    buttons.append(button);
  }
  setTimeout(() => {
    if (question?.id !== event.id) return;
    for (const button of buttons.children) button.disabled = false;
    // Enter não pode aprovar sem querer.
    buttons.children[1].focus();
  }, ANSWER_DELAY);
  box.append(effects, files, details, element("p", "note", event.undo), buttons);
  question = { id: event.id, box, buttons, chosen: null, since: performance.now() };
  mood("asking");
  add(box);
  box.scrollIntoView({ block: "nearest" });
}

function closePermission({ id }) {
  if (question?.id !== id) return;
  question.box.classList.add("closed");
  question.buttons.replaceWith(element("p", "note", question.chosen ?? "Sem resposta: contou como não."));
  // Esperar a sua resposta não é demora do Nexus.
  if (state.since) state.since += performance.now() - question.since;
  question = null;
  if (state.working) mood("running");
  $("request").focus();
}

// ---- Mensagens do nexusd ----

const paths = (verb, list) => (list.length ? [`${verb} ${list.join(", ")}`] : []);

function undoItem(item) {
  const what = item.problem ? `Fica como está: ${item.path} (${item.problem})` : `${item.deletes ? "Apaga" : "Recupera"}: ${item.path}`;
  return element("li", item.problem ? "warning" : "", what);
}

const handlers = {
  hello(event) {
    if (event.version !== VERSION) {
      showEmpty("Versões diferentes", "A janela e o nexusd são de versões diferentes. Atualize os dois e abra de novo.");
      return;
    }
    state.connected = true;
    refresh();
    $("model").textContent = `${event.model} · ${Math.round(event.window_tokens / 1024)} mil tokens`;
    const last = localStorage.getItem(LAST_PROJECT);
    showEmpty("Em qual projeto vamos trabalhar?", "O Nexus lê e muda arquivos só dentro da pasta que você escolher.", "Escolher pasta", pickProject);
    if (last) openProject(last);
  },
  busy() {
    showEmpty("Já há outra janela aberta", "O Nexus atende uma janela por vez. Feche a outra e tente de novo.", "Tentar de novo", connect);
  },
  ready(event) {
    state.project = event.project;
    if (state.opening) {
      state.folder = state.opening;
      localStorage.setItem(LAST_PROJECT, state.opening);
    }
    state.session = event.session;
    state.opening = null;
    clearTalk();
    $("project").textContent = event.project;
    showEmpty("Pronto para começar", "Peça uma mudança, uma correção ou pergunte sobre o código.");
    if (event.no_commands) note(`Nenhum programa vai rodar: ${event.no_commands}`, "warning");
    for (const notice of event.notices ?? []) note(notice, "warning");
    if (event.history?.length) {
      $("empty").hidden = true;
      for (const past of event.history) {
        const { request, answer } = past;
        add(element("div", "mine", request));
        if (answer === null) note("Não terminou.", "stopped");
        else renderAnswer(add(element("div", "answer")), answer);
        add(rating(past));
      }
      talk.scrollTop = talk.scrollHeight;
    }
    refresh();
    send({ type: "sessions" });
    $("request").focus();
  },
  sessions({ all }) {
    $("session-list").replaceChildren(...all.map(sessionButton));
    if (!all.length) $("session-list").append(element("p", "note", "As conversas deste projeto aparecem aqui."));
  },
  started() {
    Object.assign(state, { working: true, started: true, speed: null, since: performance.now() });
    refresh();
  },
  thinking() {
    endWaiting();
    // O que uma tentativa anterior escreveu não vale mais.
    if (state.tool && !state.tool.done) state.tool.node.remove();
    state.answer?.remove();
    Object.assign(state, { tool: null, answer: null });
    state.waiting = note("Pensando…", "pulse");
    mood("thinking");
  },
  answer({ text }) {
    endWaiting();
    state.answer ??= add(element("div", "answer"));
    const { answer } = state;
    answer.source = (answer.source ?? "") + text;
    soon(answer, () => renderAnswer(answer, answer.source));
  },
  tool({ text }) {
    endWaiting();
    state.tool ??= startTool();
    state.tool.text += text;
    const step = state.tool;
    // Quando a ação fica completa, `showTool` desenha a versão final.
    soon(step, () => step.done || step.complete || showWriting(step));
  },
  written({ tokens_per_second: speed }) {
    endWaiting();
    state.speed = speed;
    if (!state.tool) return;
    state.tool.complete = true;
    showTool(state.tool);
    mood("running");
  },
  step(event) {
    endWaiting();
    const step = state.tool ?? startTool();
    step.done = true;
    step.node.classList.add("done");
    step.status.textContent = ` · ${STATUS[event.status] ?? event.status}, ${event.seconds.toLocaleString("pt-BR", { minimumFractionDigits: 1, maximumFractionDigits: 1 })} s`;
    step.node.classList.toggle("failed", event.status !== "ok");
    // Numa edição que deu certo, a diferença já diz tudo.
    const enough = step.edited && event.status === "ok";
    if (event.detail && !enough) step.node.append(element("pre", "", event.detail));
    state.tool = null;
  },
  changed(event) {
    const parts = [
      ...paths("criou", event.created),
      ...paths("mudou", event.modified),
      ...paths("apagou", event.deleted),
      ...paths("tentou mudar testes, que voltaram:", event.restored),
    ];
    note(`O comando ${parts.join("; ")}`);
  },
  permission: askPermission,
  permission_closed: closePermission,
  finished(event) {
    endWaiting();
    if (event.answer !== null) {
      state.answer ??= add(element("div", "answer"));
      state.answer.source = event.answer;
      renderAnswer(state.answer, event.answer);
    } else if (event.stopped) {
      note(`Parou: ${event.stopped}`, "stopped");
    }
    if (event.untested) note("O código mudou e nada rodou depois. Confira antes de usar.", "warning");
    const facts = [];
    if (state.since) facts.push(duration((performance.now() - state.since) / 1000));
    if (state.speed) facts.push(`${Math.round(state.speed)} tokens por segundo`);
    const summary = note(facts.join(" · "));
    if (event.answer !== null) summary.append(copyButton("Copiar resposta", () => event.answer));
    if (event.task) add(rating(event));
    Object.assign(state, { working: false, started: false, answer: null, tool: null });
    refresh();
    send({ type: "sessions" });
    $("request").focus();
  },
  lesson({ task, text }) {
    const waiting = lessons.get(task);
    lessons.delete(task);
    if (waiting?.node.isConnected) lessonCard(waiting, text);
  },
  lesson_saved() {
    saving?.replaceWith(element("p", "note", "Lição guardada. Para ver ou apagar: nexusd notas."));
    saving = null;
  },
  undo_preview(event) {
    $("undo-title").textContent = `${event.title} (${event.when})`;
    $("undo-warning").hidden = !event.interrupted;
    $("undo-steps").replaceChildren(...event.steps.map(undoItem));
    $("undo-dialog").showModal();
    $("undo-no").focus();
  },
  nothing_to_undo: () => note("Nada para desfazer neste projeto."),
  undone({ left }) {
    note(left.length ? "Desfeito, menos:" : "Desfeito.");
    if (left.length) add(element("ul", "note")).append(...left.map(undoItem));
  },
  error({ text }) {
    if (state.opening) {
      state.opening = null;
      if (state.project === null) {
        localStorage.removeItem(LAST_PROJECT);
        showEmpty("Não consegui abrir essa pasta", text, "Escolher outra pasta", pickProject);
        return;
      }
    }
    note(text, "error");
  },
};

const INLINE = { code: "code", strong: "strong" };

function written(node, text) {
  node.append(...inline(text).map(([kind, piece]) => (kind ? element(INLINE[kind], "", piece) : document.createTextNode(piece))));
  return node;
}

function renderBlock({ type, language, lines: content }) {
  if (type === "code") {
    const pre = element("pre");
    const code = content.join("\n");
    paint(pre, code, language);
    return codeBox(pre, () => code);
  }
  if (type === "title") return written(element("h3"), content[0]);
  if (type === "text") return written(element("p"), content.join("\n"));
  const list = element(type === "steps" ? "ol" : "ul");
  list.append(...content.map((item) => written(element("li"), item)));
  return list;
}

const renderAnswer = (node, text) => node.replaceChildren(...blocks(text).map(renderBlock));

// ---- Entrada ----

function submit() {
  const text = $("request").value.trim();
  if (!text || state.working || !state.project) return;
  $("empty").hidden = true;
  add(element("div", "mine", text));
  talk.scrollTop = talk.scrollHeight;
  $("request").value = "";
  resize();
  state.working = true;
  refresh();
  send({ type: "ask", text });
}

function resize() {
  const box = $("request");
  box.style.height = "auto";
  box.style.height = `${box.scrollHeight + 2}px`;
}

function setTheme(name) {
  const theme = name in THEMES ? name : "";
  document.documentElement.dataset.theme = theme;
  $("theme").textContent = THEMES[theme];
  localStorage.setItem(THEME, theme);
}

$("theme").addEventListener("click", () => {
  const names = Object.keys(THEMES);
  setTheme(names[(names.indexOf(document.documentElement.dataset.theme) + 1) % names.length]);
});
for (const text of IDEAS) {
  const button = element("button", "", text);
  button.type = "button";
  // Só escreve: quem envia é a pessoa.
  button.onclick = () => { $("request").value = text; resize(); $("request").focus(); };
  $("ideas").append(button);
}
$("form").addEventListener("submit", (event) => { event.preventDefault(); submit(); });
$("request").addEventListener("input", resize);
$("request").addEventListener("keydown", (event) => {
  if (event.key === "Enter" && !event.shiftKey && !event.isComposing) { event.preventDefault(); submit(); }
});
$("cancel").addEventListener("click", () => send({ type: "cancel" }));
$("project").addEventListener("click", pickProject);
$("show-sessions").addEventListener("click", () => {
  localStorage.setItem(PANEL, $("sessions").hidden ? "sim" : "não");
  refresh();
});
$("new-session").addEventListener("click", () => openProject(state.folder));
$("undo").addEventListener("click", () => send({ type: "undo" }));
$("undo-no").addEventListener("click", () => $("undo-dialog").close());
$("undo-yes").addEventListener("click", () => { $("undo-dialog").close(); send({ type: "confirm_undo" }); });

await listen("nexus-message", ({ payload }) => {
  const event = JSON.parse(payload);
  handlers[event.type]?.(event);
});
await listen("nexus-closed", () => {
  const wasConnected = state.connected;
  endWaiting();
  if (question) closePermission({ id: question.id });
  Object.assign(state, { connected: false, working: false, started: false, project: null, answer: null, tool: null });
  refresh();
  if (wasConnected) showEmpty("O Nexus fechou", "A conversa desta sessão terminou.", "Ligar de novo", connect);
});
setTheme(localStorage.getItem(THEME) ?? "");
refresh();
connect();
