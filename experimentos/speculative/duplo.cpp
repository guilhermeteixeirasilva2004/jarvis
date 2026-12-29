// Speculative decoding com dois modelos, desenho do Guilherme (PROJETO.md, 5.3.1).
// O ajudante escreve blocos; o principal confere cada bloco numa passada só e
// aceita até o primeiro erro. Enquanto ele confere, o ajudante já escreve o
// bloco seguinte. Protótipo para medir: não faz parte do Jarvis.

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <future>
#include <string>
#include <thread>
#include <vector>

#include "ggml-backend.h"
#include "llama.h"

using Tokens = std::vector<llama_token>;
using Clock = std::chrono::steady_clock;

static const char *GREEN = "\033[32m", *YELLOW = "\033[33m", *RESET = "\033[0m";

static bool quiet = false;

static double since(Clock::time_point t) {
    return std::chrono::duration<double>(Clock::now() - t).count();
}

[[noreturn]] static void fail(const char *what) {
    fprintf(stderr, "\nerro: %s\n", what);
    exit(1);
}

struct Guess {
    llama_token token = 0;
    float probability = 0;
};

struct Model {
    llama_model *model;
    llama_context *ctx;
    const llama_vocab *vocab;
    int n_vocab;
    llama_batch batch;

    Model(const char *path, int layers, int context, int sequences, int rollback, int threads) {
        auto mp = llama_model_default_params();
        mp.n_gpu_layers = layers;
        model = llama_model_load_from_file(path, mp);
        if (!model) fail("não consegui carregar um modelo");
        auto cp = llama_context_default_params();
        cp.n_ctx = context;
        cp.n_batch = cp.n_ubatch = 512;
        cp.n_seq_max = sequences;
        cp.n_rs_seq = rollback;
        cp.n_outputs_max = 32;
        cp.n_threads = cp.n_threads_batch = threads;
        cp.type_k = cp.type_v = GGML_TYPE_Q8_0;
        cp.flash_attn_type = LLAMA_FLASH_ATTN_TYPE_ENABLED;
        cp.kv_unified = true;
        ctx = llama_init_from_model(model, cp);
        if (!ctx) fail("faltou memória para o contexto");
        vocab = llama_model_get_vocab(model);
        n_vocab = llama_vocab_n_tokens(vocab);
        batch = llama_batch_init(512, 0, 1);
    }

    llama_memory_t memory() const { return llama_get_memory(ctx); }

    // Lê os tokens na sequência 0. `all`: quer a opinião depois de cada um.
    void read(const llama_token *tokens, int n, int position, bool all) {
        for (int start = 0; start < n; start += 512) {
            int size = std::min(512, n - start);
            batch.n_tokens = size;
            for (int i = 0; i < size; i++) {
                batch.token[i] = tokens[start + i];
                batch.pos[i] = position + start + i;
                batch.n_seq_id[i] = 1;
                batch.seq_id[i][0] = 0;
                batch.logits[i] = all || start + i == n - 1;
            }
            if (llama_decode(ctx, batch) != 0) fail("a leitura falhou");
        }
    }

    // O token preferido depois do `i`-ésimo do último lote (-1: do último).
    Guess best(int i, bool with_probability) const {
        const float *logits = llama_get_logits_ith(ctx, i);
        if (!logits) fail("faltou a opinião do modelo");
        int top = std::max_element(logits, logits + n_vocab) - logits;
        Guess guess{top, 1};
        if (with_probability) {
            double sum = 0;
            for (int t = 0; t < n_vocab; t++) sum += std::exp(logits[t] - logits[top]);
            guess.probability = 1 / sum;
        }
        return guess;
    }

    Tokens tokens(const std::string &text) const {
        Tokens out(text.size() + 8);
        int n = llama_tokenize(vocab, text.data(), text.size(), out.data(), out.size(), false, true);
        if (n < 0) fail("pedido grande demais");
        out.resize(n);
        return out;
    }

    // Caracteres de controle do modelo não chegam ao terminal.
    std::string piece(llama_token token) const {
        char buffer[256];
        int n = llama_token_to_piece(vocab, token, buffer, sizeof buffer, 0, false);
        std::string text;
        for (int i = 0; i < n; i++) {
            unsigned char c = buffer[i];
            if (c == '\n' || c == '\t' || (c >= 0x20 && c != 0x7f)) text += buffer[i];
        }
        return text;
    }

    void clear() { llama_memory_clear(memory(), true); }

    std::vector<uint8_t> state() const {
        std::vector<uint8_t> data(llama_state_seq_get_size(ctx, 0));
        if (llama_state_seq_get_data(ctx, data.data(), data.size(), 0) == 0) fail("não consegui guardar o estado");
        return data;
    }

    void restore(const std::vector<uint8_t> &data) {
        clear();
        if (llama_state_seq_set_data(ctx, data.data(), data.size(), 0) == 0) fail("não consegui voltar ao estado");
    }
};

struct Options {
    int start = 3, most = 10, tokens = 300;
    float doubt = 0.4f; // abaixo disto, o ajudante fecha o bloco
    bool parallel = true;
};

struct Result {
    Tokens text;
    std::vector<double> when; // quando cada token saiu
    double seconds = 0;
    int rounds = 0, proposed = 0, accepted = 0, full = 0, ahead = 0;
};

// O que o principal descobriu, visto pela thread do ajudante.
struct Verdict {
    enum { Checking, Rejected, Accepted };
    std::atomic<int> state{Checking};
    std::atomic<llama_token> next{0};
};

// O ajudante. A sequência 0 é onde ele escreve; 1 e 2 guardam o estado logo
// depois do último token certo, para voltar quando um palpite é recusado.
struct Helper {
    Model &m;
    const Options &o;
    int saved = 1;
    int position = 0; // tokens lidos na cópia guardada
    Guess next{};     // palpite depois da cópia guardada

    void keep(int slot, int at, Guess guess) {
        llama_memory_seq_rm(m.memory(), slot, -1, -1);
        llama_memory_seq_cp(m.memory(), 0, slot, -1, -1);
        saved = slot, position = at, next = guess;
    }

    void begin(const Tokens &prompt, llama_token first) {
        m.read(&first, 1, prompt.size(), false);
        keep(1, prompt.size() + 1, m.best(-1, true));
    }

    bool ends(const Guess &g, size_t written) const {
        return written && g.probability < o.doubt;
    }

    // Escreve um bloco a partir da cópia guardada, sem ler o último token dele.
    Tokens write(int size) {
        Tokens block;
        Guess g = next;
        while (true) {
            if (ends(g, block.size())) break;
            block.push_back(g.token);
            if ((int) block.size() == size || llama_vocab_is_eog(m.vocab, g.token)) break;
            m.read(&g.token, 1, position + block.size() - 1, false);
            g = m.best(-1, true);
        }
        return block;
    }

    // Aposta que `block` inteiro vale e que o token seguinte é o seu, e escreve o
    // próximo bloco. Vazio se a aposta falhou.
    Tokens write_ahead(const Tokens &block, int size, const Verdict &verdict) {
        auto lost = [&] { return verdict.state == Verdict::Rejected; };
        // `write` pode ter parado por dúvida, com o bloco todo já lido.
        int have = llama_memory_seq_pos_max(m.memory(), 0) + 1;
        int end = position + block.size();
        if (lost()) return {};
        if (have < end) m.read(&block[have - position], end - have, have, false);
        Guess bonus = m.best(-1, true);
        if (lost() || llama_vocab_is_eog(m.vocab, bonus.token)) return {};
        m.read(&bonus.token, 1, end, false);
        Guess g = m.best(-1, true);
        int slot = 3 - saved, before = saved, at = position;
        Guess old = next;
        keep(slot, end + 1, g);
        auto wrong = [&] {
            return lost() || (verdict.state == Verdict::Accepted && verdict.next != bonus.token);
        };
        Tokens ahead;
        while (!wrong()) {
            if (ends(g, ahead.size())) break;
            ahead.push_back(g.token);
            bool late = verdict.state == Verdict::Accepted && (int) ahead.size() >= o.start;
            if ((int) ahead.size() >= size || late || llama_vocab_is_eog(m.vocab, g.token)) break;
            m.read(&g.token, 1, position + ahead.size() - 1, false);
            g = m.best(-1, true);
        }
        while (verdict.state == Verdict::Checking) std::this_thread::yield();
        if (!wrong()) return ahead;
        saved = before, position = at, next = old;
        return {};
    }

    // Volta à cópia e lê o que o principal decidiu.
    void correct(const llama_token *right, int n) {
        auto memory = m.memory();
        llama_memory_seq_rm(memory, 0, -1, -1);
        llama_memory_seq_cp(memory, saved, 0, -1, -1);
        m.read(right, n, position, false);
        keep(saved, position + n, m.best(-1, true));
    }
};

// Um pedido já lido pelo principal. Ler de novo a cada teste levaria minutos.
struct Read {
    Tokens prompt, recent;
    llama_token first;
    std::vector<uint8_t> state;
};

static void show(const Model &m, llama_token token, const char *color) {
    if (quiet) return;
    printf("%s%s%s", color, m.piece(token).c_str(), RESET);
    fflush(stdout);
}

static Result alone(Model &big, const Read &read, const Options &o) {
    big.restore(read.state);
    const Tokens &prompt = read.prompt;
    Result r;
    llama_token token = read.first;
    auto started = Clock::now();
    while (!llama_vocab_is_eog(big.vocab, token) && (int) r.text.size() < o.tokens) {
        r.text.push_back(token);
        r.when.push_back(since(started));
        show(big, token, "");
        big.read(&token, 1, prompt.size() + r.text.size() - 1, false);
        token = big.best(-1, false).token;
    }
    r.seconds = since(started);
    return r;
}

static Result together(Model &big, Model &small, const Read &read, const Options &o) {
    big.restore(read.state);
    small.clear();
    const Tokens &prompt = read.prompt;
    small.read(read.recent.data(), read.recent.size(), 0, false);

    Result r;
    Helper helper{small, o};
    // O primeiro token é do principal.
    llama_token last = read.first;
    auto started = Clock::now();
    if (llama_vocab_is_eog(big.vocab, last)) return r;
    r.text.push_back(last);
    r.when.push_back(since(started));
    show(big, last, YELLOW);
    helper.begin(read.recent, last);
    int position = prompt.size(); // onde `last` entra no principal
    int size = o.start;
    Tokens block = helper.write(size);
    bool done = false;
    while (!done) {
        Verdict verdict;
        std::future<Tokens> ahead;
        if (o.parallel) {
            ahead = std::async(std::launch::async, [&] { return helper.write_ahead(block, o.most, verdict); });
        }
        Tokens check{last};
        check.insert(check.end(), block.begin(), block.end());
        big.read(check.data(), check.size(), position, true);
        size_t right = 0;
        llama_token next = big.best(0, false).token;
        while (right < block.size() && block[right] == next) next = big.best(++right, false).token;

        bool all = right == block.size();
        verdict.next = next;
        verdict.state = all ? Verdict::Accepted : Verdict::Rejected;
        position += right + 1;
        if (!all && !llama_memory_seq_rm(big.memory(), 0, position, -1)) fail("o principal não voltou atrás");

        r.rounds++, r.proposed += block.size(), r.accepted += right, r.full += all;
        for (size_t i = 0; i <= right && !done; i++) {
            bool own = i == right;
            llama_token token = own ? next : block[i];
            done = llama_vocab_is_eog(big.vocab, token) || (int) r.text.size() >= o.tokens;
            if (done) break;
            r.text.push_back(token);
            r.when.push_back(since(started));
            show(big, token, own ? YELLOW : GREEN);
        }
        // Começa pequeno e cresce enquanto o ajudante acerta.
        size = all ? std::min(size + 2, o.most) : std::max(o.start, std::min((int) right + 1, o.most));
        Tokens ready = o.parallel ? ahead.get() : Tokens{};
        if (done) break;
        last = next;
        if (!ready.empty()) {
            r.ahead++;
            block = std::move(ready);
            continue;
        }
        Tokens certain(block.begin(), block.begin() + right);
        certain.push_back(next);
        helper.correct(certain.data(), certain.size());
        block = helper.write(size);
    }
    r.seconds = since(started);
    return r;
}

static double speed(const Result &r) { return r.seconds > 0 ? r.text.size() / r.seconds : 0; }

// Velocidade em cada trecho de 100 tokens, para ver se ela sobe com a resposta.
static void pace(const Result &r) {
    if (r.when.size() < 200) return;
    printf("    a cada 100 tokens:");
    for (size_t end = 100; end <= r.when.size(); end += 100) {
        double from = end == 100 ? 0 : r.when[end - 101];
        printf(" %.0f", 100 / (r.when[end - 1] - from));
    }
    printf("\n");
}

// Refaz o texto token a token só com o principal. Se ele escolheria outro, diz
// por quanto: diferença mínima é arredondamento; grande é erro no algoritmo.
static void audit(Model &big, const Read &read, const Tokens &text) {
    big.restore(read.state);
    big.read(&text[0], 1, read.prompt.size(), false);
    int different = 0;
    float worst = 0;
    for (size_t i = 1; i < text.size(); i++) {
        const float *logits = llama_get_logits_ith(big.ctx, -1);
        float gap = *std::max_element(logits, logits + big.n_vocab) - logits[text[i]];
        different += gap > 0;
        worst = std::max(worst, gap);
        big.read(&text[i], 1, read.prompt.size() + i, false);
    }
    printf("  conferência: %d de %zu tokens não eram o primeiro do 9B; maior diferença %.3f\n", different, text.size(), worst);
}

static std::vector<std::string> requests(const std::string &argument) {
    if (argument[0] != '@') return {argument};
    std::ifstream file(argument.substr(1));
    std::vector<std::string> all(1);
    for (std::string line; std::getline(file, line);) {
        if (line == "---") all.emplace_back();
        else all.back() += line + "\n";
    }
    return all;
}

int main(int argc, char **argv) {
    if (argc < 8) {
        fprintf(stderr,
                "uso: duplo PASTA_DAS_BIBLIOTECAS PRINCIPAL CAMADAS AJUDANTE PEDIDO|@ARQUIVO TOKENS REGULAGEM...\n"
                "regulagem: bloco,máximo,paralelo,dúvida  (ex.: 3,10,1,0.4)\n"
                "uma regulagem mostra o texto; várias mostram só os números\n");
        return 2;
    }
    std::vector<Options> tunings;
    int most = 0;
    for (int i = 7; i < argc; i++) {
        Options o;
        int parallel = 1;
        if (sscanf(argv[i], "%d,%d,%d,%f", &o.start, &o.most, &parallel, &o.doubt) != 4) fail("regulagem inválida");
        o.parallel = parallel, o.tokens = atoi(argv[6]);
        if (o.start < 1 || o.most < o.start || o.most > 30 || o.tokens < 1) fail("regulagem fora da faixa");
        most = std::max(most, o.most);
        tunings.push_back(o);
    }
    quiet = tunings.size() > 1;
    const char *size = getenv("CONTEXTO");
    int context = size ? atoi(size) : 4096;

    llama_log_set([](ggml_log_level level, const char *text, void *) {
        if (level == GGML_LOG_LEVEL_ERROR) fputs(text, stderr);
    }, nullptr);
    ggml_backend_load_all_from_path(argv[1]);
    llama_backend_init();
    if (!llama_supports_gpu_offload()) fail("a placa de vídeo não carregou; confira LD_LIBRARY_PATH");
    Model big(argv[2], atoi(argv[3]), context, 1, most, 10);
    const char *helper_size = getenv("CONTEXTO_AJUDANTE");
    int helper_context = helper_size ? atoi(helper_size) : context;
    Model small(argv[4], 99, helper_context, 3, 0, 2);
    if (big.n_vocab != small.n_vocab) fail("os dois modelos têm vocabulários diferentes");

    for (const std::string &request : requests(argv[5])) {
        Tokens prompt = big.tokens("<|im_start|>user\n" + request + "<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n");
        int spare = tunings[0].tokens + 2 * most + 4;
        if ((int) prompt.size() + spare > context) fail("o pedido não cabe no contexto");
        auto started = Clock::now();
        big.clear();
        big.read(prompt.data(), prompt.size(), 0, false);
        llama_token first = big.best(-1, false).token;
        double reading = since(started);
        // O ajudante só vê o fim da conversa, até onde cabe nele.
        size_t fits = std::min(prompt.size(), (size_t) (helper_context - spare));
        Read read{prompt, Tokens(prompt.end() - fits, prompt.end()), first, big.state()};
        if (!quiet) printf("\n=== 9B sozinho ===\n");
        Result one = alone(big, read, tunings[0]);
        printf("\n%zu tokens lidos em %.0f s; o ajudante vê os últimos %zu\n  9B sozinho: %.1f tokens/s\n", prompt.size(), reading, fits, speed(one));
        pace(one);
        for (const Options &o : tunings) {
            if (!quiet) printf("\n=== seu algoritmo: %sverde = ajudante%s, %samarelo = 9B%s ===\n", GREEN, RESET, YELLOW, RESET);
            Result two = together(big, small, read, o);
            if (!quiet) printf("\n\n");
            printf("  bloco %d a %d, %s, dúvida %.2f: %.1f tokens/s (%.2fx); %d rodadas, %d de %d aceitos (%.0f%%), %d adiantados úteis\n",
                   o.start, o.most, o.parallel ? "paralelo" : "em fila", o.doubt, speed(two), speed(two) / speed(one),
                   two.rounds, two.accepted, two.proposed, two.proposed ? 100.0 * two.accepted / two.proposed : 0, two.ahead);
            pace(two);
            if (&o == &tunings[0] && !getenv("SEM_CONFERENCIA")) audit(big, read, two.text);
            fflush(stdout);
        }
    }
    // As bibliotecas da placa às vezes travam ao descarregar; o sistema libera tudo.
    _Exit(0);
}
