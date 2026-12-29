# uso: liga14.sh CAMADAS_NA_PLACA [PALPITES]   (sem palpites = 14B sozinho)
B=$HOME/.local/opt/llama.cpp-b13758; M=$HOME/.local/share/nexus/models
export LD_LIBRARY_PATH=$B/llama-b13758:$B/cudart-llama-b13758-bin-ubuntu-cuda-12.8-x64
D=; [ -n "$2" ] && D="--spec-type draft-simple -devd CUDA0 -md $M/qwen2.5-coder-1.5b-instruct-q4_k_m.gguf -ngld 99 -ctkd q8_0 -ctvd q8_0 --spec-draft-n-max $2"
exec systemd-run --user --scope --quiet --collect --slice=nexus.slice -- choom -n 500 -- $B/llama-b13758/llama-server -m $M/qwen2.5-coder-14b-instruct-q4_k_m.gguf -lm none -c 16384 -ngl $1 -t 10 $D -fa on -ctk q8_0 -ctv q8_0 --cache-ram 0 --ctx-checkpoints 8 -np 1 --host 127.0.0.1 --port 8080
