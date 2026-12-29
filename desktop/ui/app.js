// A tela só mostra e responde. Todo texto entra por `textContent`: o que vem do
// modelo, de arquivos e de programas nunca vira HTML.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const { open: chooseFolder } = window.__TAURI__.dialog;

const VERSION = 1;
// Um clique que já estava a caminho não pode aprovar a pergunta que apareceu.
const ANSWER_DELAY = 500;
const LAST_PROJECT = "ultimo-projeto";
const STATUS = { ok: "feito", denied: "recusada", error: "deu erro", rejected: "não executada" };

const $ = (id) => document.getElementById(id);
const talk = $("talk");
const state = { project: null, opening: null, working: false, started: false, connected: false, answer: null, tool: null, waiting: null, speed: null };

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

function refresh() {
  const ready = state.connected && state.project !== null;
  $("request").disabled = !ready;
  $("submit").disabled = !ready || state.working;
  $("submit").hidden = state.working;
  $("cancel").hidden = !state.working;
  // Antes disso ainda não há tarefa para cancelar.
  $("cancel").disabled = !state.started;
  $("undo").disabled = !ready || state.working;
  $("project").disabled = !state.connected || state.working;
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
  showEmpty("Ligando o Jarvis…", "Na primeira vez, ele confere o arquivo do modelo e pode levar alguns segundos.");
  try {
    await invoke("connect");
  } catch (error) {
    showEmpty("O Jarvis não ligou", String(error), "Tentar de novo", connect);
  }
}

function openProject(project) {
  state.opening = project;
  send({ type: "open", project });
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
  const names = { edit_file: "Editar", read_file: "Ler", list_files: "Listar", search: "Procurar", search_text: "Procurar", remember: "Anotar" };
  return [names[tool] ?? tool, String(args.path ?? args.query ?? args.pattern ?? args.text ?? "")];
}

function lines(text, className) {
  return text.split("\n").map((line) => element("span", className, line || " "));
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
  step.title.replaceChildren(element("b", "", verb), ` ${target}`);
  const { old, new: added } = call.arguments;
  if (call.tool === "edit_file" && typeof added === "string") {
    step.body.replaceChildren(...lines(typeof old === "string" ? old : "", "old"), ...lines(added, "new"));
    if (!old) step.body.querySelector(".old")?.remove();
    step.node.open = true;
    step.edited = true;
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

function askPermission(event) {
  const box = element("section", "permission");
  box.setAttribute("role", "alertdialog");
  box.setAttribute("aria-label", "O Jarvis pede permissão");
  box.append(element("h2", "", "O Jarvis pede permissão"), element("p", "", `Nível ${event.risk}: ${event.why}.`));
  const effects = element("ul");
  for (const effect of event.effects) effects.append(element("li", "", effect));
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
  box.append(effects, details, element("p", "note", event.undo), buttons);
  question = { id: event.id, box, buttons, chosen: null };
  add(box);
  box.scrollIntoView({ block: "nearest" });
}

function closePermission({ id }) {
  if (question?.id !== id) return;
  question.box.classList.add("closed");
  question.buttons.replaceWith(element("p", "note", question.chosen ?? "Sem resposta: contou como não."));
  question = null;
  $("request").focus();
}

// ---- Mensagens do jarvisd ----

const paths = (verb, list) => (list.length ? [`${verb} ${list.join(", ")}`] : []);

function undoItem(item) {
  const what = item.problem ? `Fica como está: ${item.path} (${item.problem})` : `${item.deletes ? "Apaga" : "Recupera"}: ${item.path}`;
  return element("li", item.problem ? "warning" : "", what);
}

const handlers = {
  hello(event) {
    if (event.version !== VERSION) {
      showEmpty("Versões diferentes", "A janela e o jarvisd são de versões diferentes. Atualize os dois e abra de novo.");
      return;
    }
    state.connected = true;
    $("model").textContent = `${event.model} · ${Math.round(event.window_tokens / 1024)} mil tokens`;
    const last = localStorage.getItem(LAST_PROJECT);
    showEmpty("Em qual projeto vamos trabalhar?", "O Jarvis lê e muda arquivos só dentro da pasta que você escolher.", "Escolher pasta", pickProject);
    if (last) openProject(last);
  },
  busy() {
    showEmpty("Já há outra janela aberta", "O Jarvis atende uma janela por vez. Feche a outra e tente de novo.", "Tentar de novo", connect);
  },
  ready(event) {
    state.project = event.project;
    if (state.opening) localStorage.setItem(LAST_PROJECT, state.opening);
    state.opening = null;
    clearTalk();
    $("project").textContent = event.project;
    showEmpty("Pronto para começar", "Peça uma mudança, uma correção ou pergunte sobre o código.");
    if (event.no_commands) note(`Nenhum programa vai rodar: ${event.no_commands}`, "warning");
    for (const notice of event.notices ?? []) note(notice, "warning");
    refresh();
    $("request").focus();
  },
  started() {
    Object.assign(state, { working: true, started: true, speed: null });
    refresh();
  },
  thinking() {
    endWaiting();
    // O que uma tentativa anterior escreveu não vale mais.
    if (state.tool && !state.tool.done) state.tool.node.remove();
    state.answer?.remove();
    Object.assign(state, { tool: null, answer: null });
    state.waiting = note("Pensando…");
  },
  answer({ text }) {
    endWaiting();
    state.answer ??= add(element("div", "answer"));
    const follow = talk.scrollHeight - talk.scrollTop - talk.clientHeight < 90;
    state.answer.append(text);
    if (follow) talk.scrollTop = talk.scrollHeight;
  },
  tool({ text }) {
    endWaiting();
    state.tool ??= startTool();
    state.tool.text += text;
    state.tool.body.textContent = state.tool.text;
  },
  written({ tokens_per_second: speed }) {
    endWaiting();
    state.speed = speed;
    if (state.tool) showTool(state.tool);
  },
  step(event) {
    endWaiting();
    const step = state.tool ?? startTool();
    step.done = true;
    step.status.textContent = ` · ${STATUS[event.status] ?? event.status}, ${event.seconds.toFixed(1)} s`;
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
      renderAnswer(state.answer, event.answer);
    } else if (event.stopped) {
      note(`Parou: ${event.stopped}`, "stopped");
    }
    if (state.speed) note(`${Math.round(state.speed)} tokens por segundo`);
    Object.assign(state, { working: false, started: false, answer: null, tool: null });
    refresh();
    $("request").focus();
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

/** Blocos de código em caixas; o resto como veio. */
function renderAnswer(node, text) {
  node.replaceChildren();
  text.split(/^```[^\n]*\n?/m).forEach((part, index) => {
    if (part) node.append(index % 2 ? element("pre", "", part.replace(/\n$/, "")) : part);
  });
}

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

$("form").addEventListener("submit", (event) => { event.preventDefault(); submit(); });
$("request").addEventListener("input", resize);
$("request").addEventListener("keydown", (event) => {
  if (event.key === "Enter" && !event.shiftKey && !event.isComposing) { event.preventDefault(); submit(); }
});
$("cancel").addEventListener("click", () => send({ type: "cancel" }));
$("project").addEventListener("click", pickProject);
$("undo").addEventListener("click", () => send({ type: "undo" }));
$("undo-no").addEventListener("click", () => $("undo-dialog").close());
$("undo-yes").addEventListener("click", () => { $("undo-dialog").close(); send({ type: "confirm_undo" }); });

await listen("jarvis-message", ({ payload }) => {
  const event = JSON.parse(payload);
  handlers[event.type]?.(event);
});
await listen("jarvis-closed", () => {
  const wasConnected = state.connected;
  endWaiting();
  if (question) closePermission({ id: question.id });
  Object.assign(state, { connected: false, working: false, started: false, project: null, answer: null, tool: null });
  refresh();
  if (wasConnected) showEmpty("O Jarvis fechou", "A conversa desta sessão terminou.", "Ligar de novo", connect);
});
refresh();
connect();
