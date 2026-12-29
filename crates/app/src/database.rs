//! Cria e atualiza o `nexus.db`. Cada módulo é dono das suas tabelas; aqui só
//! se decide a ordem em que elas nascem.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::Duration;

use nexus_agent_adapters::{FEEDBACK_SCHEMA, SESSIONS_SCHEMA, UNDONE_SCHEMA};
use nexus_memory_adapters::NOTES_SCHEMA;
use rusqlite::{Connection, TransactionBehavior};

/// A posição é a versão do banco. Só se acrescenta no fim: o que já foi
/// aplicado em algum banco nunca muda.
const MIGRATIONS: &[&str] = &[
    SESSIONS_SCHEMA,
    NOTES_SCHEMA,
    FEEDBACK_SCHEMA,
    UNDONE_SCHEMA,
];

#[derive(Debug, thiserror::Error)]
pub enum DatabaseError {
    #[error("não consegui abrir o banco: {0}")]
    Io(#[from] io::Error),
    #[error("não consegui preparar o banco: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("o banco é da versão {found}, e este Nexus só conhece até a {known}")]
    TooNew { found: usize, known: usize },
}

/// Deixa o banco na versão atual, criando-o se faltar. Antes de mudar um banco
/// que já tem dados, guarda uma cópia ao lado dele.
pub fn prepare(path: &Path) -> Result<(), DatabaseError> {
    apply(path, MIGRATIONS)
}

fn apply(path: &Path, migrations: &[&str]) -> Result<(), DatabaseError> {
    if let Some(dir) = path.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        fs::set_permissions(dir, Permissions::from_mode(0o700))?;
    }
    private(path, false)?;
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "FULL")?;

    let found = version(&connection)?;
    if found > 0 && found < migrations.len() {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".v{found}.bak"));
        // Uma cópia que já exista é de uma tentativa que não terminou.
        private(Path::new(&name), true)?;
        connection.execute(
            "VACUUM INTO ?1",
            [name
                .to_str()
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidFilename))?],
        )?;
        File::open(&name)?.sync_all()?;
    }

    // Lê a versão de novo já com a trava: outro processo pode ter migrado.
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let found = version(&transaction)?;
    let pending = migrations.get(found..).ok_or(DatabaseError::TooNew {
        found,
        known: migrations.len(),
    })?;
    for migration in pending {
        transaction.execute_batch(migration)?;
    }
    if !pending.is_empty() {
        transaction.pragma_update(
            None,
            "user_version",
            i64::try_from(migrations.len()).map_err(io::Error::other)?,
        )?;
        tracing::info!(from = found, to = migrations.len(), "database migrated");
    }
    transaction.commit()?;
    Ok(())
}

fn version(connection: &Connection) -> rusqlite::Result<usize> {
    let version: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(usize::try_from(version).unwrap_or(usize::MAX))
}

/// Só o dono lê. O SQLite dá a mesma permissão aos arquivos auxiliares.
fn private(path: &Path, truncate: bool) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(truncate)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(Permissions::from_mode(0o600))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const FIRST: &str = "CREATE TABLE a (x TEXT) STRICT;";
    const SECOND: &str = "CREATE TABLE b (x TEXT) STRICT; INSERT INTO b SELECT x FROM a;";

    /// Pasta que some no fim do teste.
    struct Fresh(PathBuf);

    impl Drop for Fresh {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fresh(test: &str) -> (Fresh, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nexus-db-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("nexus.db");
        (Fresh(dir), path)
    }

    fn text(path: &Path, query: &str) -> String {
        Connection::open(path)
            .unwrap()
            .query_row(query, [], |row| row.get(0))
            .unwrap()
    }

    fn sql(path: &Path, command: &str) {
        Connection::open(path)
            .unwrap()
            .execute_batch(command)
            .unwrap();
    }

    #[test]
    fn a_new_database_is_private_and_can_be_prepared_again() {
        let (_dir, path) = fresh("new");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "").unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
        prepare(&path).unwrap();
        prepare(&path).unwrap();
        assert_eq!(text(&path, "SELECT count(*) || '' FROM agent_tasks"), "0");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        assert_eq!(
            fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1,
            "sem cópia"
        );
    }

    #[test]
    fn migrating_keeps_the_data_and_a_copy_of_the_old_version() {
        let (_dir, path) = fresh("migrate");
        apply(&path, &[FIRST]).unwrap();
        sql(&path, "INSERT INTO a VALUES ('nota')");
        apply(&path, &[FIRST, SECOND]).unwrap();
        assert_eq!(text(&path, "SELECT x FROM b"), "nota");

        let copy = path.with_file_name("nexus.db.v1.bak");
        assert_eq!(text(&copy, "SELECT x FROM a"), "nota");
        assert_eq!(text(&copy, "SELECT count(*) || '' FROM sqlite_schema"), "1");
        assert_eq!(
            fs::metadata(copy).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn a_failed_migration_changes_nothing_and_can_be_repeated() {
        let (_dir, path) = fresh("failed");
        apply(&path, &[FIRST]).unwrap();
        sql(&path, "INSERT INTO a VALUES ('nota')");
        let broken = format!("{SECOND} SELECT nada;");
        for _ in 0..2 {
            assert!(apply(&path, &[FIRST, &broken]).is_err());
        }
        assert_eq!(text(&path, "SELECT count(*) || '' FROM sqlite_schema"), "1");
        apply(&path, &[FIRST, SECOND]).unwrap();
        assert_eq!(text(&path, "SELECT x FROM b"), "nota");
    }

    #[test]
    fn a_database_from_a_newer_version_is_refused() {
        let (_dir, path) = fresh("newer");
        apply(&path, &[FIRST, SECOND]).unwrap();
        let error = apply(&path, &[FIRST]).unwrap_err();
        assert!(matches!(
            error,
            DatabaseError::TooNew { found: 2, known: 1 }
        ));
    }
}
