/// Soma os valores do caixa, em centavos.
pub fn soma(a: i64, b: i64) -> i64 {
    a + b
}

/// Total de todas as vendas do dia.
pub fn total(vendas: &[i64]) -> i64 {
    vendas.iter().fold(0, |acumulado, venda| soma(acumulado, *venda))
}
