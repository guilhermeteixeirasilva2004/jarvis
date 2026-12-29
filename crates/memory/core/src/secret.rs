//! Reconhece segredos pelo formato. Não pega todos: é uma rede a mais, e quem
//! aprova a nota ainda vê o texto inteiro.

/// Começo de chaves conhecidas.
const KEY_PREFIXES: &[&str] = &[
    "AIza",
    "AKIA",
    "ASIA",
    "eyJ",
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "glpat-",
    "hf_",
    "npm_",
    "pypi-",
    "rk_live_",
    "sk-",
    "sk_live_",
    "xoxb-",
    "xoxp-",
];
/// Letras depois do prefixo para valer como chave.
const MIN_AFTER_PREFIX: usize = 12;
/// Nomes que, seguidos de `:` ou `=`, anunciam um segredo.
const SECRET_LABELS: &[&str] = &[
    "senha",
    "password",
    "passwd",
    "pwd",
    "passphrase",
    "token",
    "secret",
    "segredo",
    "api_key",
    "apikey",
    "api-key",
    "api key",
    "access_key",
    "private_key",
    "chave",
];
/// Estes também valem com "é" ou "is" logo adiante: "a senha do wifi é ...".
const PASSWORD_WORDS: &[&str] = &["senha", "password", "passwd", "passphrase"];
const WORDS_UNTIL_IS: usize = 6;
/// Sequência longa com letras e números misturados, como uma chave.
const MIN_RANDOM: usize = 20;
const MIN_RANDOM_DIGITS: usize = 3;

#[must_use]
pub fn looks_like_secret(text: &str) -> bool {
    text.contains("-----BEGIN")
        || text.split(|c: char| !is_key_char(c)).any(is_key)
        || has_credentials_in_url(text)
        || has_label_with_value(&text.to_lowercase())
        || says_a_password(&text.to_lowercase())
}

/// Mais rígida, para código, onde `token = x` é comum: só uma chave de formato
/// conhecido ou uma chave privada.
#[must_use]
pub fn holds_key(line: &str) -> bool {
    let known =
        |word: &str| word.bytes().any(|byte| byte.is_ascii_digit()) && has_known_prefix(word);
    (line.contains("-----BEGIN ") && line.contains("PRIVATE KEY-----"))
        || line.split(|c: char| !is_key_char(c)).any(known)
}

fn has_known_prefix(word: &str) -> bool {
    KEY_PREFIXES.iter().any(|prefix| {
        word.strip_prefix(prefix)
            .is_some_and(|rest| rest.len() >= MIN_AFTER_PREFIX)
    })
}

const fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+')
}

fn is_key(word: &str) -> bool {
    let digits = word.bytes().filter(u8::is_ascii_digit).count();
    let random = word.len() >= MIN_RANDOM
        && digits >= MIN_RANDOM_DIGITS
        && word.bytes().any(|byte| byte.is_ascii_alphabetic());
    has_known_prefix(word) || random
}

/// `https://usuario:senha@servidor`
fn has_credentials_in_url(text: &str) -> bool {
    text.split("://").skip(1).any(|rest| {
        let authority = rest.split(['/', ' ', '?', '#']).next().unwrap_or_default();
        authority
            .split_once('@')
            .is_some_and(|(user, _)| user.contains(':'))
    })
}

fn has_label_with_value(lower: &str) -> bool {
    SECRET_LABELS.iter().any(|label| {
        lower.match_indices(label).any(|(start, _)| {
            let rest = lower.get(start + label.len()..).unwrap_or_default();
            let rest = rest.trim_start_matches(['"', '\'', '`', ' ']);
            rest.strip_prefix([':', '='])
                .is_some_and(|value| value.chars().any(char::is_alphanumeric))
        })
    })
}

fn says_a_password(lower: &str) -> bool {
    let words: Vec<&str> = lower.split_whitespace().collect();
    words.iter().enumerate().any(|(at, word)| {
        PASSWORD_WORDS.iter().any(|name| word.contains(name))
            && words
                .iter()
                .skip(at + 1)
                .take(WORDS_UNTIL_IS)
                .any(|next| matches!(*next, "é" | "eh" | "is"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_recognized() {
        for secret in [
            "a senha do wifi da oficina é batata",
            "Senha: abc",
            "o password is hunter2",
            "\"token\": \"x1\"",
            "API_KEY=abc",
            "usa a chave = 42",
            "clone de https://joao:abc@git.local/x",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            // Montadas aqui para o gitleaks não achar que são de verdade.
            &format!("use {}{}", "ghp_", "a".repeat(36)),
            &format!("aws {}{}", "AKIA", "ABCDEFGHIJKLMNOP"),
            &format!("valor {}", "a1b2c3d4".repeat(4)),
        ] {
            assert!(looks_like_secret(secret), "{secret}");
        }
    }

    #[test]
    fn code_is_not_a_key_but_a_key_in_code_is() {
        let key = format!("let k = \"{}{}\";", "ghp_", "a1b2".repeat(9));
        let private = format!("-----BEGIN {} KEY-----", "RSA PRIVATE");
        for bad in [key, private] {
            assert!(holds_key(&bad), "{bad}");
        }
        for fine in [
            "let token = next_token(&input);",
            "password: SecretString,",
            "npm_config_registry_address = x",
            "checksum = \"a1b2c3d4a1b2c3d4a1b2c3d4a1b2c3d4\"",
            "https://x:y@example.com",
        ] {
            assert!(!holds_key(fine), "{fine}");
        }
    }

    #[test]
    fn ordinary_facts_are_not() {
        for fact in [
            "responda curto",
            "o servidor de testes usa a porta 4317",
            "decidimos usar SQLite; ver crates/agent/adapters/src/sessions.rs",
            "nunca guardar senha no projeto, só no .env",
            "a função calcula_desconto_em_porcentagem_do_frete não arredonda",
            "documentação em https://docs.rs/rusqlite/0.44.0",
            "o token do modelo fica no cofre",
        ] {
            assert!(!looks_like_secret(fact), "{fact}");
        }
    }
}
