import json,subprocess,sys,time,urllib.request as u,glob,re
S='/tmp/claude-1000/s/344831562129/scratchpad'; J='~/Documentos/jarvis'
def post(p,b,t=600): return json.load(u.urlopen(u.Request('http://127.0.0.1:8080'+p,json.dumps(b).encode(),{'Content-Type':'application/json'}),timeout=t))
def pid(): return subprocess.run(['pgrep','-f','llama-server .*--port 8080'],capture_output=True,text=True).stdout.split()
def off():
    for p in pid(): subprocess.run(['kill',p])
    while pid(): time.sleep(.5)
def vram(): return subprocess.check_output(['nvidia-smi','--query-gpu=memory.used,memory.free','--format=csv,noheader'],text=True).strip()
text='\n'.join(open(f).read() for f in sorted(glob.glob(J+'/crates/**/*.rs',recursive=True)))
for ctx in map(int,sys.argv[1:]):
    off()
    r=subprocess.run(['bash',S+'/liga.sh','Qwen3.5-9B-Q4_K_M.gguf','--reasoning','off','-c',str(ctx),'--ctx-checkpoints','8'],stdout=subprocess.PIPE,text=True)
    if r.returncode: print(ctx,'NÃO ABRIU',r.stdout[-500:],flush=True); continue
    print(f'== {ctx}: VRAM usada, livre: {vram()}',flush=True)
    ids=post('/tokenize',{'content':text})['tokens']
    for n in (2000,int(ctx*.9)):
        try: t=post('/completion',{'prompt':ids[:n],'n_predict':120,'temperature':0,'ignore_eos':True})['timings']
        except Exception as e: print(' falhou',n,e,flush=True); break
        rss=[l for l in open(f'/proc/{pid()[-1]}/status') if 'VmRSS' in l][0].split()[1]
        print(f" {t['prompt_n']} lidos: leitura {t['prompt_per_second']:.0f}/s ({t['prompt_ms']/1000:.0f}s), escrita {t['predicted_per_second']:.1f}/s, VRAM {vram()}, RAM {int(rss)//1024} MB",flush=True)
