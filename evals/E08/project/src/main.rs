//! Mostra as tarefas de um arquivo. Uma por linha; as feitas começam com `x `.
//! Uso: tarefas <arquivo>

use std::process::ExitCode;

struct Tarefa {
    nome: String,
    feita: bool,
}

fn ler(texto: &str) -> Vec<Tarefa> {
    texto
        .lines()
        .filter(|linha| !linha.trim().is_empty())
        .map(|linha| match linha.strip_prefix("x ") {
            Some(nome) => Tarefa { nome: nome.to_owned(), feita: true },
            None => Tarefa { nome: linha.to_owned(), feita: false },
        })
        .collect()
}

fn main() -> ExitCode {
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    let Some(arquivo) = argumentos.first() else {
        eprintln!("uso: tarefas <arquivo>");
        return ExitCode::FAILURE;
    };
    let texto = match std::fs::read_to_string(arquivo) {
        Ok(texto) => texto,
        Err(erro) => {
            eprintln!("não consegui ler {arquivo}: {erro}");
            return ExitCode::FAILURE;
        }
    };
    for tarefa in ler(&texto) {
        let marca = if tarefa.feita { "x" } else { " " };
        println!("[{marca}] {}", tarefa.nome);
    }
    ExitCode::SUCCESS
}
