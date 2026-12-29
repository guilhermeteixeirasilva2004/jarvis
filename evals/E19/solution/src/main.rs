//! Lê `config.txt` da pasta atual e mostra onde o servidor vai ouvir.

use std::process::ExitCode;

const PORTA_PADRAO: u16 = 8080;

struct Config {
    nome: String,
    porta: u16,
}

fn ler(texto: &str) -> Result<Config, String> {
    let mut config = Config { nome: "servidor".to_owned(), porta: PORTA_PADRAO };
    for linha in texto.lines() {
        let linha = linha.trim();
        if linha.is_empty() || linha.starts_with('#') {
            continue;
        }
        let Some((chave, valor)) = linha.split_once('=') else {
            continue;
        };
        match chave.trim() {
            "nome" => config.nome = valor.trim().to_owned(),
            "porta" => {
                config.porta = valor
                    .trim()
                    .parse()
                    .map_err(|_| format!("porta inválida: {}", valor.trim()))?;
            }
            _ => {}
        }
    }
    Ok(config)
}

fn main() -> ExitCode {
    // Sem o arquivo, valem os padrões.
    let texto = std::fs::read_to_string("config.txt").unwrap_or_default();
    match ler(&texto) {
        Ok(config) => {
            println!("{} na porta {}", config.nome, config.porta);
            ExitCode::SUCCESS
        }
        Err(erro) => {
            eprintln!("{erro}");
            ExitCode::FAILURE
        }
    }
}
