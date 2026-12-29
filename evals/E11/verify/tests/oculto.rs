use loja::{Customer, Pedido};

#[test]
fn nome_novo_funciona() {
    let pedido = Pedido::new(Customer::new("Ana"), 990);
    assert_eq!(pedido.comprador, Customer::new("Ana"));
    assert_eq!(pedido.resumo(), "Ana: 990");
}
