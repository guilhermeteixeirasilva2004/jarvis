import json,urllib.request as u,subprocess
for n,p,k in [("aquece","oi",4),("codigo","Escreva em Rust uma função que valida CPF, com 5 testes. Só o código.",150)]:
    r=u.Request("http://127.0.0.1:8080/v1/chat/completions",json.dumps({"messages":[{"role":"user","content":p}],"max_tokens":k,"temperature":0}).encode(),{"Content-Type":"application/json"})
    t=json.load(u.urlopen(r,timeout=60))["timings"]
print("código:",round(t["predicted_per_second"],1),"tok/s; aceitos",t.get("draft_n_accepted"),"de",t.get("draft_n"),flush=True)
print(subprocess.run("nvidia-smi --query-gpu=memory.free --format=csv,noheader",shell=True,capture_output=True,text=True).stdout.strip(),"livres na placa")
