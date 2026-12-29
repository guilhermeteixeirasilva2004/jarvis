//! Lista de tarefas. Uso: tarefas add <texto> | list | done <número>

use std::fs;
use std::io;
use std::process::ExitCode;

const ARQUIVO: &str = "tarefas.txt";

fn ler() -> io::Result<Vec<String>> {
    match fs::read_to_string(ARQUIVO) {
        Ok(texto) => Ok(texto.lines().map(str::to_owned).collect()),
        Err(erro) if erro.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(erro) => Err(erro),
    }
}

fn salvar(tarefas: &[String]) -> io::Result<()> {
    fs::write(ARQUIVO, tarefas.iter().map(|t| format!("{t}\n")).collect::<String>())
}

fn executar(argumentos: &[String]) -> Result<(), String> {
    let mut tarefas = ler().map_err(|erro| erro.to_string())?;
    match argumentos {
        [comando, texto @ ..] if comando == "add" && !texto.is_empty() => {
            tarefas.push(format!("[ ] {}", texto.join(" ")));
        }
        [comando] if comando == "list" => {
            for (numero, tarefa) in tarefas.iter().enumerate() {
                println!("{}. {tarefa}", numero + 1);
            }
            return Ok(());
        }
        [comando, numero] if comando == "done" => {
            let tarefa = numero
                .parse::<usize>()
                .ok()
                .and_then(|numero| tarefas.get_mut(numero.checked_sub(1)?))
                .ok_or("não existe essa tarefa")?;
            *tarefa = tarefa.replacen("[ ]", "[x]", 1);
        }
        _ => return Err("uso: tarefas add <texto> | list | done <número>".to_owned()),
    }
    salvar(&tarefas).map_err(|erro| erro.to_string())
}

fn main() -> ExitCode {
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    match executar(&argumentos) {
        Ok(()) => ExitCode::SUCCESS,
        Err(erro) => {
            eprintln!("{erro}");
            ExitCode::FAILURE
        }
    }
}
