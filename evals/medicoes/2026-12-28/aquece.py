"""Aquecimento: aceitacao do 3B ao longo de respostas longas, bloco fixo de 8, temperatura 0."""
import json, os, subprocess, time, urllib.request
S = os.path.dirname(os.path.abspath(__file__)); H = os.path.expanduser("~")
O = H + "/.local/opt/llama.cpp-b13758"; M = H + "/.local/share/jarvis/models/qwen2.5-coder-"
K = 8
P = {"codigo": "Escreva em Rust um programa completo de lista de tarefas no terminal que salva em arquivo: adicionar, listar, concluir, remover, editar, tratamento de erros e muitos testes. Só código.",
     "json": "Gere só um JSON com 30 produtos de loja, cada um com id, nome, preco, estoque e categoria.",
     "texto": "Escreva um guia longo e detalhado, em português, sobre como funcionam processos no Linux, com pelo menos 12 parágrafos.",
     "mudancas": "Escreva, em sequência e sem títulos: um parágrafo longo sobre processos no Linux, depois uma receita de feijoada, depois uma função em Rust que valida CPF, depois um poema sobre o mar, depois um JSON com 5 carros, depois a história do Brasil Império."}
env = dict(os.environ, LD_LIBRARY_PATH=f"{O}/llama-b13758:{O}/cudart-llama-b13758-bin-ubuntu-cuda-12.8-x64")
log = open(S + "/aquece.log", "w")
p = subprocess.Popen([O + "/llama-b13758/llama-server", "-m", M + "7b-instruct-q4_k_m.gguf", "-ngl", "99", "--host", "127.0.0.1", "--port", "8096", "-c", "4096", "-np", "1",
    "--spec-type", "draft-simple", "-md", M + "3b-instruct-q4_k_m.gguf", "-devd", "CUDA0", "-ngld", "99", "--spec-draft-n-max", str(K)], stdout=log, stderr=log, env=env)
res = {}
try:
    for _ in range(60):
        assert p.poll() is None, "servidor caiu"
        try: urllib.request.urlopen("http://127.0.0.1:8096/health", timeout=2); break
        except OSError: time.sleep(1)
    for name, q in P.items():
        b = {"messages": [{"role": "user", "content": q}], "temperature": 0, "max_tokens": 1200, "stream": True, "timings_per_token": True, "cache_prompt": False}
        r = urllib.request.Request("http://127.0.0.1:8096/v1/chat/completions", json.dumps(b).encode(), {"Content-Type": "application/json"})
        ev, txt = [], []
        for l in urllib.request.urlopen(r, timeout=120):
            if not l.startswith(b"data: {"): continue
            d = json.loads(l[6:]); t = d.get("timings")
            if d.get("choices"): txt.append(d["choices"][0]["delta"].get("content") or "")
            if t: ev.append((t["predicted_n"], t.get("draft_n", 0), t.get("draft_n_accepted", 0)))
        res[name] = {"ev": ev, "txt": txt}
        assert ev and ev[-1][1] > 0, f"sem dados de rascunho: {ev[-2:]}"
        # rodadas = saltos do contador acumulado
        rd, last = [], (0, 0, 0)
        for e in ev:
            if e[1] != last[1]: rd.append((e[0], e[1] - last[1], e[2] - last[2])); last = e
        res[name]["rodadas"] = rd
        n = ev[-1][0]; print(f"{name}: {n} tokens, {len(rd)} rodadas, aceitos {ev[-1][2]}/{ev[-1][1]}")
        for a in range(0, n, 150):
            x = [r for r in rd if a < r[0] <= a + 150]
            w = "".join(txt[a:a + 150]).split(); g = [tuple(w[i:i+5]) for i in range(len(w) - 4)]
            if x: print(f"  tokens {a:4}-{a+150:4}: aceitacao {100*sum(r[2] for r in x)/sum(r[1] for r in x):3.0f}%  rodadas cheias {100*sum(r[2] == r[1] for r in x)/len(x):3.0f}%  5-gramas unicos {100*len(set(g))/max(1,len(g)):3.0f}%", flush=True)
finally:
    p.terminate(); p.wait(); json.dump(res, open(S + "/aquece.json", "w"))
