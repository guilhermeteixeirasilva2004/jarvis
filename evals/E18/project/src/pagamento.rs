/// Taxa do cartão: 3% do valor, com mínimo de R$ 1,00.
pub fn taxa_do_cartao(centavos: u64) -> u64 {
    (centavos * 3 / 100).max(100)
}

/// Valor de cada parcela, com a sobra na primeira.
pub fn parcelas(centavos: u64, vezes: u64) -> Vec<u64> {
    let parcela = centavos / vezes;
    let mut todas = vec![parcela; vezes as usize];
    todas[0] += centavos % vezes;
    todas
}
