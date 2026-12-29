#!/bin/bash
# m1_run.sh MODELO PORTA : sobe o servidor, mede VRAM, roda os 20 pedidos, encerra
O=~/.local/opt/llama.cpp-b13758
export LD_LIBRARY_PATH=$O/llama-b13758:$O/cudart-llama-b13758-bin-ubuntu-cuda-12.8-x64
S=/tmp/claude-1000/s/344831562129/scratchpad; LOG=$S/server-$2.log
$O/llama-b13758/llama-server -m "$1" --host 127.0.0.1 --port $2 -ngl 99 -c 16384 -np 1 --jinja >$LOG 2>&1 &
P=$!; trap 'kill $P 2>/dev/null; wait $P 2>/dev/null' EXIT
for i in $(seq 90); do curl -sf -m 2 http://127.0.0.1:$2/health >/dev/null && break; kill -0 $P || { tail -20 $LOG; exit 1; }; sleep 1; done
for m in ${MODES:-auto required}; do echo "-- $m"; python3 $S/m1_tools.py $2 $m; done
echo "VRAM total usada: $(nvidia-smi --query-gpu=memory.used --format=csv,noheader)"
grep -iE 'offloaded|n_ctx  |out of memory|failed' $LOG | head
