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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desconto_por_quantidade() {
        for (quantidade, esperado) in [(9, 0), (10, 50), (49, 50), (50, 100)] {
            assert_eq!(desconto(quantidade, 1_000), esperado);
        }
    }

    #[test]
    fn frete_por_peso_e_valor() {
        assert_eq!(frete(2, 20_000), 1_500);
        assert_eq!(frete(2, 20_001), 0);
    }
}
