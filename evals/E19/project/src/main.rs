//! Lê `config.txt` da pasta atual e mostra onde o servidor vai ouvir.

const PORTA: u16 = 8080;

struct Config {
    nome: String,
}

fn ler(texto: &str) -> Config {
    let mut config = Config { nome: "servidor".to_owned() };
    for linha in texto.lines() {
        let linha = linha.trim();
        if linha.is_empty() || linha.starts_with('#') {
            continue;
        }
        if let Some((chave, valor)) = linha.split_once('=')
            && chave.trim() == "nome"
        {
            config.nome = valor.trim().to_owned();
        }
    }
    config
}

fn main() {
    // Sem o arquivo, valem os padrões.
    let texto = std::fs::read_to_string("config.txt").unwrap_or_default();
    let config = ler(&texto);
    println!("{} na porta {PORTA}", config.nome);
}
