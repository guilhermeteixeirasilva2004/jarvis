import json,urllib.request as u,subprocess
P={"codigo":"Escreva em Rust uma função que valida CPF, com 5 testes. Só o código.","texto":"Explique em 2 parágrafos o que é um índice de banco de dados."}
for n,p in P.items():
    r=u.Request("http://127.0.0.1:8080/v1/chat/completions",json.dumps({"messages":[{"role":"user","content":p}],"max_tokens":200,"temperature":0}).encode(),{"Content-Type":"application/json"})
    t=json.load(u.urlopen(r,timeout=170))["timings"]
    print(n,round(t["predicted_per_second"],1),"tok/s; aceitos",t.get("draft_n_accepted"),"de",t.get("draft_n"))
r=u.Request("http://127.0.0.1:8080/v1/chat/completions",json.dumps({"messages":[{"role":"user","content":open("~/Documentos/nexus/crates/agent/core/src/run.rs").read()[:9000]+"\nresuma em uma frase"}],"max_tokens":20,"temperature":0}).encode(),{"Content-Type":"application/json"})
t=json.load(u.urlopen(r,timeout=170))["timings"]; print("leitura",t["prompt_n"],"tokens a",round(t["prompt_per_second"]),"tok/s")
print(subprocess.run("nvidia-smi --query-gpu=memory.used,memory.free --format=csv,noheader; free -m | sed -n 2,3p; systemctl --user show nexus.slice -p MemoryCurrent",shell=True,capture_output=True,text=True).stdout)
