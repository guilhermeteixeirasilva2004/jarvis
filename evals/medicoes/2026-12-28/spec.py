"""spec.py CONFIG... : mede tokens/s, aceitacao e igualdade com a base (temperatura 0)."""
import json, os, subprocess, sys, time, urllib.request
S = os.path.dirname(os.path.abspath(__file__)); H = os.path.expanduser("~")
O = H + "/.local/opt/llama.cpp-b13758"; M = H + "/.local/share/jarvis/models/"
T, D = M + "qwen2.5-coder-7b-instruct-q4_k_m.gguf", M + "qwen2.5-coder-3b-instruct-q4_k_m.gguf"
CPU = ["--device", "none", "-t", "10"]
def dr(k): return ["--spec-type", "draft-simple", "-md", D, "-devd", "CUDA0", "-ngld", "99", "--spec-draft-n-max", str(k)]
CFG = {"ram": CPU, "ram+3b_k3": CPU + dr(3), "ram+3b_k6": CPU + dr(6), "ram+3b_k10": CPU + dr(10),
       "gpu": ["-ngl", "99"], "gpu+3b_k3": ["-ngl", "99"] + dr(3), "gpu+3b_k6": ["-ngl", "99"] + dr(6)}
P = {"codigo": "Escreva em Rust uma função que valida CPF, com testes. Só o código.",
     "json": "Gere só um JSON com 6 produtos de loja, cada um com id, nome, preco, estoque e categoria.",
     "texto": "Explique em português, em dois parágrafos, o que é um processo no Linux."}
# contexto longo: RAM com a GPU ajudando na leitura (-ngl 0) contra tudo na GPU
RG = ["-ngl", "0", "-t", "10"]; Q8 = ["-ctk", "q8_0", "-ctv", "q8_0", "-fa", "on"]
CTX = {"ctx32k_gpu": ["-ngl", "99", "-c", "32768"], "ctx64k_gpu_q8": ["-ngl", "99", "-c", "65536", *Q8],
       "ctx32k_ram": [*RG, "-c", "32768"], "ctx32k_ram+3b": [*RG, "-c", "32768", *dr(6)]}
DOC = "".join(open(H + "/Documentos/jarvis/" + f).read() for f in ("PROJETO.md",))[:24000]
LONG = {"longo": "<data>" + DOC + "</data>\nEm um parágrafo: quais são os níveis de permissão e o padrão de cada um?"}
CFG.update(CTX); args = sys.argv[1:]
if "gpu+3b_k6" in args: args += list(CTX)
env = dict(os.environ, LD_LIBRARY_PATH=f"{O}/llama-b13758:{O}/cudart-llama-b13758-bin-ubuntu-cuda-12.8-x64")
def post(q, n):
    b = {"messages": [{"role": "user", "content": q}], "temperature": 0, "max_tokens": n, "cache_prompt": False}
    r = urllib.request.Request("http://127.0.0.1:8095/v1/chat/completions", json.dumps(b).encode(), {"Content-Type": "application/json"})
    return json.load(urllib.request.urlopen(r, timeout=400))
for c in args:
    log = open(f"{S}/spec-{c}.log", "w")
    p = subprocess.Popen([O + "/llama-b13758/llama-server", "-m", T, "--host", "127.0.0.1", "--port", "8095", *([] if c in CTX else ["-c", "4096"]), "-np", "1", *CFG[c]],
                         stdout=log, stderr=log, env=env)
    try:
        for _ in range(60):
            if p.poll() is not None: break
            try: urllib.request.urlopen("http://127.0.0.1:8095/health", timeout=2); break
            except OSError: time.sleep(1)
        if p.poll() is not None: print(c, "NAO INICIOU, ver", log.name); continue
        post("oi", 8)
        out, ntot, ttot = {}, 0, 0
        bf = f"{S}/spec-base-{c.split('+')[0]}.json"
        base = json.load(open(bf)) if "+" in c and c not in CTX and os.path.exists(bf) else {}
        for k, q in (LONG if c in CTX else P).items():
            r = post(q, 128); t = r["timings"]; out[k] = r["choices"][0]["message"]["content"]
            n, a = t.get("draft_n", 0), t.get("draft_n_accepted", 0)
            ntot += t["predicted_n"]; ttot += t["predicted_ms"] / 1000
            print(f"{c:11} {k:7} {t['predicted_per_second']:6.1f} t/s  aceitos {a}/{n}  igual a base: {out[k] == base[k] if base else '-'}  leitura {t['prompt_n']} tokens a {t['prompt_per_second']:.0f} t/s", flush=True)
        v = subprocess.run(["nvidia-smi", "--query-gpu=memory.used", "--format=csv,noheader"], capture_output=True, text=True).stdout.strip()
        rss = next(int(l.split()[1]) // 1024 for l in open(f"/proc/{p.pid}/status") if l.startswith("VmRSS"))
        print(f"{c:11} TOTAL   {ntot/ttot:6.1f} t/s  VRAM {v}  RAM do processo {rss} MiB", flush=True)
        if "+" not in c and c not in CTX: json.dump(out, open(bf, "w"))
    except Exception as e: print(c, "ERRO", repr(e))
    finally: p.terminate(); p.wait()
