//! Envio dos pedidos.

const BASE: u64 = 1_290;
const POR_QUILO: u64 = 350;
const GRATIS_A_PARTIR_DE: u64 = 25_000;

/// Valor do envio, em centavos. Quilo incompleto conta como inteiro.
pub fn custo(gramas: u64, compra: u64) -> u64 {
    if compra >= GRATIS_A_PARTIR_DE {
        return 0;
    }
    BASE + gramas.div_ceil(1_000) * POR_QUILO
}

/// Dias úteis até chegar.
pub fn prazo(mesma_cidade: bool) -> u32 {
    if mesma_cidade { 2 } else { 7 }
}
