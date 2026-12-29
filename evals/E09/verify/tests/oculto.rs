//! Compara com a função original em muitas entradas.

mod original;

#[test]
fn faz_o_mesmo_que_antes() {
    let linhas = [
        "ana;café;2;1590", "bia;pão;10;80", "ana;pão;9;80", "caio;leite;12;499", "bia;café;1;1590",
        "", "torta", "ana;café;x;10", "ana;café;1;-5", " bia ; sal ; 3 ; 250 ", "ana;a;b;c;d", "davi;açúcar;0;300",
    ];
    for semente in 0..500_usize {
        let texto: Vec<&str> = (0..semente % 14)
            .map(|passo| linhas[(semente * 7 + passo * (semente % 5 + 1)) % linhas.len()])
            .collect();
        let texto = texto.join("\n");
        assert_eq!(vendas::relatorio(&texto), original::relatorio(&texto), "{texto}");
    }
}
