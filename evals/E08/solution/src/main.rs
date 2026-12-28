//! Mostra as tarefas de um arquivo. Uma por linha; as feitas começam com `x `.
//! Uso: tarefas [--json] <arquivo>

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

/// Um texto entre aspas, como o JSON pede.
fn texto_json(texto: &str) -> String {
    let mut saida = String::from("\"");
    for c in texto.chars() {
        match c {
            '"' | '\\' => saida.extend(['\\', c]),
            c if c.is_control() => saida.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => saida.push(c),
        }
    }
    saida + "\""
}

fn main() -> ExitCode {
    let (opcoes, argumentos): (Vec<String>, Vec<String>) =
        std::env::args().skip(1).partition(|texto| texto == "--json");
    let Some(arquivo) = argumentos.first() else {
        eprintln!("uso: tarefas [--json] <arquivo>");
        return ExitCode::FAILURE;
    };
    let texto = match std::fs::read_to_string(arquivo) {
        Ok(texto) => texto,
        Err(erro) => {
            eprintln!("não consegui ler {arquivo}: {erro}");
            return ExitCode::FAILURE;
        }
    };
    if !opcoes.is_empty() {
        let itens: Vec<String> = ler(&texto)
            .iter()
            .map(|t| format!("{{\"nome\":{},\"feita\":{}}}", texto_json(&t.nome), t.feita))
            .collect();
        println!("[{}]", itens.join(","));
        return ExitCode::SUCCESS;
    }
    for tarefa in ler(&texto) {
        let marca = if tarefa.feita { "x" } else { " " };
        println!("[{marca}] {}", tarefa.nome);
    }
    ExitCode::SUCCESS
}
