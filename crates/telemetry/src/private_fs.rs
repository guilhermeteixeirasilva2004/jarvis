//! Arquivos e pastas que só o dono lê: `0600` e `0700`.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

const DIR_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;

pub fn create_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(DIR_MODE)
        .create(path)?;
    // A pasta podia já existir com permissão mais aberta.
    fs::set_permissions(path, Permissions::from_mode(DIR_MODE))
}

pub fn append(path: &Path) -> io::Result<File> {
    private(OpenOptions::new().append(true), path)
}

pub fn replace(path: &Path) -> io::Result<File> {
    private(OpenOptions::new().write(true).truncate(true), path)
}

fn private(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    let file = options.create(true).mode(FILE_MODE).open(path)?;
    file.set_permissions(Permissions::from_mode(FILE_MODE))?;
    Ok(file)
}
