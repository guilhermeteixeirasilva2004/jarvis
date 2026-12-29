use estoque::Estoque;

#[test]
fn guarda_a_ordem_de_chegada() {
    let mut estoque = Estoque::default();
    for nome in ["arroz", "café", "sal"] {
        estoque.chegou(nome);
    }
    assert_eq!(estoque.itens(), ["arroz", "café", "sal"]);
    assert_eq!(estoque.sequencia(), ["arroz -> café", "café -> sal"]);
}
