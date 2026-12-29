//! O formato dos argumentos vem do servidor e vai para o modelo e para o
//! `llama-server`. Só passa um subconjunto que os dois entendem: um esquema
//! estranho faria falhar todos os pedidos, e não só essa ferramenta.

use serde_json::{Map, Value, json};

const MAX_DEPTH: usize = 6;
const MAX_NODES: usize = 200;
const MAX_NAME: usize = 64;
const MAX_HINT: usize = 100;
const MAX_CHOICES: usize = 50;

/// Texto de fora em uma linha, sem nada invisível.
pub(super) fn plain(text: &str, limit: usize) -> String {
    let hidden = |c: char| {
        matches!(c, '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
            | '\u{E0000}'..='\u{E0FFF}')
    };
    let shown: String = text.chars().filter(|c| !hidden(*c)).collect();
    let words = shown.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ").chars().take(limit).collect()
}

struct Simplifier<'a> {
    root: &'a Value,
    nodes: usize,
}

/// `None` se não dá para usar.
pub(super) fn simplify(schema: &Value) -> Option<Value> {
    let mut simplifier = Simplifier {
        root: schema,
        nodes: 0,
    };
    let simple = simplifier.object(schema, 0)?;
    simple.get("properties").is_some().then_some(simple)
}

impl Simplifier<'_> {
    fn value(&mut self, schema: &Value, depth: usize) -> Option<Value> {
        self.nodes += 1;
        if depth > MAX_DEPTH || self.nodes > MAX_NODES {
            return None;
        }
        if let Some(target) = schema.get("$ref") {
            let target = self.root.pointer(target.as_str()?.strip_prefix('#')?)?;
            return self.value(target, depth + 1);
        }
        let mut simple = if let Some(choices) = schema.get("enum") {
            let choices = choices.as_array()?;
            let usable =
                (1..=MAX_CHOICES).contains(&choices.len()) && choices.iter().all(is_short_scalar);
            usable.then(|| json!({"enum": choices}))?
        } else if let Some(only) = schema.get("const") {
            is_short_scalar(only).then(|| json!({"const": only}))?
        } else if let Some(options) = schema.get("anyOf").or_else(|| schema.get("oneOf")) {
            let options = options.as_array()?.iter();
            let options: Option<Vec<_>> = options
                .map(|option| self.value(option, depth + 1))
                .collect();
            json!({"anyOf": options.filter(|all| !all.is_empty())?})
        } else {
            match schema.get("type")? {
                Value::Array(kinds) => {
                    let kinds: Option<Vec<_>> = kinds
                        .iter()
                        .map(|kind| self.kind(kind.as_str()?, schema, depth))
                        .collect();
                    json!({"anyOf": kinds.filter(|all| !all.is_empty())?})
                }
                kind => self.kind(kind.as_str()?, schema, depth)?,
            }
        };
        if let (Some(hint), Some(simple)) = (
            schema.get("description").and_then(Value::as_str),
            simple.as_object_mut(),
        ) {
            simple.insert("description".to_owned(), plain(hint, MAX_HINT).into());
        }
        Some(simple)
    }

    fn kind(&mut self, kind: &str, schema: &Value, depth: usize) -> Option<Value> {
        match kind {
            "string" | "number" | "integer" | "boolean" | "null" => Some(json!({"type": kind})),
            "array" => {
                let items = self.value(schema.get("items")?, depth + 1)?;
                Some(json!({"type": "array", "items": items}))
            }
            "object" => self.object(schema, depth),
            _ => None,
        }
    }

    fn object(&mut self, schema: &Value, depth: usize) -> Option<Value> {
        if schema.get("type").and_then(Value::as_str) != Some("object") {
            return None;
        }
        let empty = Map::new();
        let given = match schema.get("properties") {
            Some(given) => given.as_object()?,
            None if depth == 0 => &empty,
            // Um objeto livre: qualquer campo vale.
            None => return Some(json!({"type": "object"})),
        };
        let mut properties = Map::new();
        for (name, schema) in given {
            let usable = (1..=MAX_NAME).contains(&name.len())
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte));
            if !usable {
                return None;
            }
            properties.insert(name.clone(), self.value(schema, depth + 1)?);
        }
        let required = match schema.get("required") {
            Some(required) => required.as_array()?.as_slice(),
            None => &[],
        };
        let known = |name: &Value| {
            name.as_str()
                .is_some_and(|name| properties.contains_key(name))
        };
        required.iter().all(known).then(|| {
            json!({
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false,
            })
        })
    }
}

fn is_short_scalar(value: &Value) -> bool {
    match value {
        Value::String(text) => text.len() <= MAX_NAME && !text.contains(char::is_control),
        Value::Array(_) | Value::Object(_) => false,
        _ => true,
    }
}

/// O que falta ou sobra nos argumentos. Os tipos, quem confere é o servidor.
pub(super) fn problem(schema: &Value, arguments: &Value) -> Option<String> {
    let Some(arguments) = arguments.as_object() else {
        return Some("the arguments must be an object".to_owned());
    };
    let required = schema.get("required").and_then(Value::as_array);
    let missing = required
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .find(|name| !arguments.contains_key(*name));
    if let Some(name) = missing {
        return Some(format!("missing field `{name}`"));
    }
    let known = schema.get("properties");
    arguments
        .keys()
        .find(|name| known.is_none_or(|known| known.get(name.as_str()).is_none()))
        .map(|_| "there is a field that this tool does not have".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_what_the_model_server_understands() {
        let schema = json!({
            "type": "object", "title": "X", "$schema": "https://x",
            "$defs": {"Cor": {"type": "string", "enum": ["azul", "verde"], "title": "Cor"}},
            "properties": {
                "cor": {"$ref": "#/$defs/Cor", "description": "a\n\u{202e}cor"},
                "nome": {"type": "string", "pattern": "^(a+)+$", "minLength": 1,
                         "description": "o\u{200b} nome\n\ndele"},
                "n": {"anyOf": [{"type": "integer"}, {"type": "null"}], "default": null},
                "m": {"type": ["string", "null"]},
                "l": {"type": "array", "items": {"type": "number"}},
                "o": {"type": "object"},
            },
            "required": ["nome"],
        });
        assert_eq!(
            simplify(&schema).unwrap(),
            json!({
                "type": "object",
                "properties": {
                    "cor": {"enum": ["azul", "verde"]},
                    "nome": {"type": "string", "description": "o nome dele"},
                    "n": {"anyOf": [{"type": "integer"}, {"type": "null"}]},
                    "m": {"anyOf": [{"type": "string"}, {"type": "null"}]},
                    "l": {"type": "array", "items": {"type": "number"}},
                    "o": {"type": "object"},
                },
                "required": ["nome"],
                "additionalProperties": false,
            })
        );
        let nothing = json!({"type": "object"});
        assert_eq!(simplify(&nothing).unwrap()["properties"], json!({}));
    }

    #[test]
    fn refuses_what_it_cannot_represent() {
        let field = |schema: Value| json!({"type": "object", "properties": {"a": schema}});
        for schema in [
            json!([]),
            json!({}),
            json!({"type": "string"}),
            json!({"type": "object", "required": ["b"]}),
            json!({"type": "object", "properties": {"a\nb": {"type": "string"}}}),
            field(json!({"type": "estranho"})),
            field(json!({"type": "array"})),
            field(json!({"$ref": "https://x/y"})),
            field(json!({"$ref": "#/properties/a"})),
            field(json!({"enum": []})),
            field(json!({"enum": [{"x": 1}]})),
            field(json!({"anyOf": []})),
        ] {
            assert_eq!(simplify(&schema), None, "{schema}");
        }
        // Uma referência que se multiplica não pode ocupar a memória.
        let bomb = json!({"type": "object", "$defs": {"a": {"anyOf": vec![json!({"$ref": "#/$defs/a"}); 20]}},
            "properties": {"a": {"$ref": "#/$defs/a"}}});
        assert_eq!(simplify(&bomb), None);
    }

    #[test]
    fn arguments_must_have_the_fields() {
        let schema = simplify(&json!({"type": "object", "required": ["a"],
            "properties": {"a": {"type": "string"}, "b": {"type": "string"}}}))
        .unwrap();
        assert_eq!(problem(&schema, &json!({"a": "x", "b": "y"})), None);
        assert!(
            problem(&schema, &json!({"b": "x"}))
                .unwrap()
                .contains("`a`")
        );
        assert!(problem(&schema, &json!({"a": "x", "c": 1})).is_some());
        assert!(problem(&schema, &json!([])).is_some());
    }
}
