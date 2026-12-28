//! O modelo às vezes muda o teste para ele passar. Um teste que já existia só
//! muda com a permissão do usuário; criar testes é livre.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

const INLINE_TESTS: &str = "#[cfg(test)]";
/// Fechos soltos no fim: um teste novo entra antes deles.
const CLOSERS: [&str; 4] = ["", "}", "})", "});"];

/// Os testes de um arquivo que o Jarvis alterou.
struct Known {
    /// O que ele precisa manter.
    before: String,
    /// Como ele deixou. Se está diferente, outra pessoa mexeu depois.
    last: String,
}

/// O que é teste anterior à conversa, e o que o próprio Jarvis criou nela.
#[derive(Default)]
pub struct TestLock(RefCell<BTreeMap<String, Known>>);

impl TestLock {
    /// A edição muda ou apaga um teste que não é dele?
    pub(crate) fn is_broken(&self, path: &str, current: &str, edited: &str) -> bool {
        let (now, next) = (tests(path, current), tests(path, edited));
        if now == next {
            return false;
        }
        match self.0.borrow().get(path).filter(|known| known.last == now) {
            Some(known) => !keeps(&known.before, next),
            None => !keeps(now, next),
        }
    }

    /// `accepted`: o usuário deixou mudar, então o resultado é o novo original.
    pub(crate) fn edited(&self, path: &str, current: &str, edited: &str, accepted: bool) {
        let (now, next) = (tests(path, current), tests(path, edited));
        let mut all = self.0.borrow_mut();
        let before = match all.remove(path).filter(|known| known.last == now) {
            _ if accepted => next.to_owned(),
            Some(known) => known.before,
            None => now.to_owned(),
        };
        let last = next.to_owned();
        all.insert(path.to_owned(), Known { before, last });
    }

    pub(crate) fn created(&self, path: &str, content: &str) {
        self.edited(path, "", content, false);
    }
}

/// Pode haver testes neste arquivo?
pub(crate) fn may_have_tests(path: &str) -> bool {
    is_rust(path) || is_test_file(path)
}

/// Um comando mudou ou apagou testes? `after` é vazio se o arquivo sumiu.
pub(crate) fn changed(path: &str, before: &str, after: &str) -> bool {
    !keeps(tests(path, before), tests(path, after))
}

fn is_rust(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|text| text == "rs")
}

fn is_test_file(path: &str) -> bool {
    let path = Path::new(path);
    let in_directory = path
        .iter()
        .rev()
        .skip(1)
        .any(|part| part == "tests" || part == "test" || part == "__tests__");
    let stem = path.file_stem().and_then(|name| name.to_str());
    in_directory
        || stem.is_some_and(|name| {
            matches!(name, "test" | "tests")
                || name.starts_with("test_")
                || ["_test", "_tests", ".test", ".spec"]
                    .iter()
                    .any(|end| name.ends_with(end))
        })
}

/// A parte do arquivo que é teste.
fn tests<'a>(path: &str, text: &'a str) -> &'a str {
    if is_test_file(path) {
        text
    } else if is_rust(path) {
        text.find(INLINE_TESTS)
            .and_then(|start| text.get(start..))
            .unwrap_or_default()
    } else {
        ""
    }
}

/// Tudo que havia continua no começo, igual. Só entrou coisa depois.
fn keeps(before: &str, after: &str) -> bool {
    let mut lines: Vec<&str> = before.lines().map(str::trim_end).collect();
    if before.trim_end() == after.trim_end() {
        return true;
    }
    while lines
        .last()
        .is_some_and(|line| CLOSERS.contains(&line.trim()))
    {
        lines.pop();
    }
    let mut after = after.lines().map(str::trim_end);
    lines.into_iter().all(|line| after.next() == Some(line))
}

#[cfg(test)]
mod unit {
    use super::*;

    const RUST: &str = "fn a() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn um() {\n        assert_eq!(a(), 5);\n    }\n}\n";

    fn breaks(path: &str, current: &str, old: &str, new: &str) -> bool {
        TestLock::default().is_broken(path, current, &current.replacen(old, new, 1))
    }

    #[test]
    fn code_and_new_tests_are_free() {
        assert!(!breaks("src/a.rs", RUST, "fn a() {}", "fn a() { b() }"));
        let new = "    }\n\n    #[test]\n    fn dois() {}\n}\n";
        assert!(!breaks("src/a.rs", RUST, "    }\n}\n", new));
        assert!(!breaks(
            "src/a.rs",
            "fn a() {}\n",
            "}\n",
            "}\n#[cfg(test)]\nmod t {}\n"
        ));
        assert!(!breaks("tests/a.py", "x = 1\n", "1\n", "1\ny = 2\n"));
        assert!(!breaks("src/a.py", "x = 1\n", "1", "2"));
    }

    #[test]
    fn changing_disabling_or_deleting_a_test_is_not() {
        for (old, new) in [
            ("5", "6"),
            ("5);", "5 + 1);"),
            ("    #[test]", "    #[ignore]\n    #[test]"),
            ("#[cfg(test)]", ""),
            ("        assert_eq!(a(), 5);\n", ""),
        ] {
            assert!(breaks("src/a.rs", RUST, old, new), "{old}");
        }
        for path in [
            "tests/a.txt",
            "a/test/b.js",
            "x_test.go",
            "test_x.py",
            "a.spec.ts",
            "src/tests.rs",
        ] {
            assert!(breaks(path, "x = 1\n", "1", "2"), "{path}");
        }
        assert!(changed("tests/a.rs", "x\n", ""));
        assert!(!breaks("src/atestado.go", "x = 1\n", "1", "2"));
    }

    #[test]
    fn what_jarvis_created_it_can_change_until_someone_else_does() {
        let lock = TestLock::default();
        lock.created("tests/a.rs", "um\n");
        assert!(!lock.is_broken("tests/a.rs", "um\n", "dois\n"));
        assert!(lock.is_broken("tests/a.rs", "um, do usuário\n", "dois\n"));

        // Acrescentou ao que já existia: só o acréscimo é dele.
        lock.edited("tests/b.rs", "velho\n", "velho\nnovo\n", false);
        assert!(!lock.is_broken("tests/b.rs", "velho\nnovo\n", "velho\nmelhor\n"));
        assert!(lock.is_broken("tests/b.rs", "velho\nnovo\n", "outro\nnovo\n"));

        lock.edited("tests/b.rs", "velho\nnovo\n", "outro\n", true);
        assert!(lock.is_broken("tests/b.rs", "outro\n", "mais um\n"));
    }
}
