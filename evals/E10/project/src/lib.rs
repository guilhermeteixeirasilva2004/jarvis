//! Preço final de uma compra, em centavos.

/// Desconto por quantidade: 5% a partir de 10 unidades e 10% a partir de 50.
pub fn desconto(quantidade: u32, valor: u64) -> u64 {
    if quantidade >= 50 {
        valor / 10
    } else if quantidade >= 10 {
        valor / 20
    } else {
        0
    }
}

/// Frete: R$ 12,00 mais R$ 1,50 por quilo; grátis acima de R$ 200,00.
pub fn frete(quilos: u64, valor: u64) -> u64 {
    if valor > 20_000 {
        0
    } else {
        1_200 + quilos * 150
    }
}
