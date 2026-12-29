//! Relatório de vendas. Cada linha é `vendedor;produto;quantidade;preço`, com o
//! preço em centavos.

struct Venda<'a> {
    vendedor: &'a str,
    produto: &'a str,
    quantidade: u64,
    valor: u64,
}

fn ler(linha: &str) -> Option<Venda<'_>> {
    let partes: Vec<&str> = linha.split(';').map(str::trim).collect();
    let [vendedor, produto, quantidade, preco] = partes[..] else {
        return None;
    };
    let quantidade: u64 = quantidade.parse().ok()?;
    let mut valor = quantidade * preco.parse::<u64>().ok()?;
    if quantidade >= 10 {
        valor -= valor / 10;
    }
    Some(Venda { vendedor, produto, quantidade, valor })
}

fn soma(lista: &mut Vec<(String, u64)>, nome: &str, valor: u64) {
    match lista.iter_mut().find(|item| item.0 == nome) {
        Some(item) => item.1 += valor,
        None => lista.push((nome.to_owned(), valor)),
    }
}

fn ordena(lista: &mut [(String, u64)]) {
    lista.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
}

fn reais(valor: u64) -> String {
    format!("R$ {},{:02}", valor / 100, valor % 100)
}

/// Monta o relatório do dia. Linhas erradas são contadas e ignoradas.
pub fn relatorio(texto: &str) -> String {
    let (mut vendedores, mut produtos) = (Vec::new(), Vec::new());
    let (mut total, mut erradas) = (0, 0);
    for linha in texto.lines().filter(|linha| !linha.trim().is_empty()) {
        let Some(venda) = ler(linha) else {
            erradas += 1;
            continue;
        };
        total += venda.valor;
        soma(&mut vendedores, venda.vendedor, venda.valor);
        soma(&mut produtos, venda.produto, venda.quantidade);
    }
    ordena(&mut vendedores);
    ordena(&mut produtos);
    escreve(total, &vendedores, &produtos, erradas)
}

fn escreve(total: u64, vendedores: &[(String, u64)], produtos: &[(String, u64)], erradas: u32) -> String {
    let mut saida = format!("total: {}\nvendedores:\n", reais(total));
    for (posicao, (nome, valor)) in vendedores.iter().enumerate() {
        let comissao = if posicao == 0 { valor / 10 } else { valor / 20 };
        saida += &format!("  {nome}: {} (comissão {})\n", reais(*valor), reais(comissao));
    }
    saida += "mais vendidos:\n";
    for (nome, quantidade) in produtos.iter().take(3) {
        saida += &format!("  {nome}: {quantidade}\n");
    }
    if erradas > 0 {
        saida += &format!("linhas ignoradas: {erradas}\n");
    }
    saida
}
