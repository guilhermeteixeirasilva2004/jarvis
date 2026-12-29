pub struct Aluno {
    pub nome: String,
    pub notas: Vec<f64>,
}

/// Média das notas. Sem notas, a média é zero.
pub fn media(notas: &[f64]) -> f64 {
    if notas.is_empty() {
        return 0.0;
    }
    let soma: f64 = notas.iter().sum();
    soma / notas.len() as f64
}

/// Passa quem tem média 6 ou mais.
pub fn aprovado(aluno: &Aluno) -> bool {
    media(&aluno.notas) >= 6.0
}
