use crate::Cliente;

/// Uma compra, sempre de um Cliente.
pub struct Pedido {
    pub comprador: Cliente,
    pub centavos: u64,
}

impl Pedido {
    pub fn new(comprador: Cliente, centavos: u64) -> Self {
        Self {
            comprador,
            centavos,
        }
    }

    pub fn resumo(&self) -> String {
        format!("{}: {}", self.comprador.nome, self.centavos)
    }
}
