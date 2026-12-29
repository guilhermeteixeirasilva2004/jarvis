//! Relatório de vendas. Cada linha é `vendedor;produto;quantidade;preço`, com o
//! preço em centavos.

/// Monta o relatório do dia. Linhas erradas são contadas e ignoradas.
pub fn relatorio(texto: &str) -> String {
    let mut vendedores: Vec<(String, u64)> = Vec::new();
    let mut produtos: Vec<(String, u64)> = Vec::new();
    let mut total = 0;
    let mut erradas = 0;
    for linha in texto.lines() {
        if linha.trim().is_empty() {
            continue;
        }
        let partes: Vec<&str> = linha.split(';').map(str::trim).collect();
        if partes.len() != 4 {
            erradas += 1;
            continue;
        }
        let quantidade: u64 = match partes[2].parse() {
            Ok(quantidade) => quantidade,
            Err(_) => {
                erradas += 1;
                continue;
            }
        };
        let preco: u64 = match partes[3].parse() {
            Ok(preco) => preco,
            Err(_) => {
                erradas += 1;
                continue;
            }
        };
        let mut valor = quantidade * preco;
        if quantidade >= 10 {
            valor -= valor / 10;
        }
        total += valor;
        let mut achou = false;
        for vendedor in &mut vendedores {
            if vendedor.0 == partes[0] {
                vendedor.1 += valor;
                achou = true;
            }
        }
        if !achou {
            vendedores.push((partes[0].to_owned(), valor));
        }
        let mut achou = false;
        for produto in &mut produtos {
            if produto.0 == partes[1] {
                produto.1 += quantidade;
                achou = true;
            }
        }
        if !achou {
            produtos.push((partes[1].to_owned(), quantidade));
        }
    }
    vendedores.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    produtos.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut saida = String::new();
    saida.push_str(&format!("total: R$ {},{:02}\n", total / 100, total % 100));
    saida.push_str("vendedores:\n");
    for (posicao, (nome, valor)) in vendedores.iter().enumerate() {
        let comissao = if posicao == 0 { valor / 10 } else { valor / 20 };
        saida.push_str(&format!(
            "  {nome}: R$ {},{:02} (comissão R$ {},{:02})\n",
            valor / 100,
            valor % 100,
            comissao / 100,
            comissao % 100
        ));
    }
    saida.push_str("mais vendidos:\n");
    for (nome, quantidade) in produtos.iter().take(3) {
        saida.push_str(&format!("  {nome}: {quantidade}\n"));
    }
    if erradas > 0 {
        saida.push_str(&format!("linhas ignoradas: {erradas}\n"));
    }
    saida
}
