//! Les préférences, la bibliothèque et les icônes partagent la même règle
//! d’écriture. Le fichier précédent reste lisible jusqu’au remplacement.
use serde::Serialize;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::Path,
};
use uuid::Uuid;

pub(super) fn load(dir: &Path, file: &str) -> Value {
    fs::read(dir.join(file))
        .ok()
        .and_then(|bytes| decode(&bytes).ok())
        .unwrap_or_default()
}

/// Les exports de la première version pouvaient comporter un indicateur UTF-8.
pub(crate) fn decode(bytes: &[u8]) -> serde_json::Result<Value> {
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
}

/// Chaque écriture possède son propre fichier provisoire sur le même volume.
/// On ferme le fichier avant de le remplacer, y compris si Windows doit
/// libérer un verrou ou si la sérialisation rencontre une erreur.
pub(crate) fn replace_file(
    dir: &Path,
    name: &str,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let staging = dir.join(format!(".{}.tmp", Uuid::new_v4()));
    let mut buffer = BufWriter::new(File::create_new(&staging)?);
    let flushed = write(&mut buffer)
        .and_then(|()| buffer.flush())
        .and_then(|()| buffer.get_ref().sync_all());
    drop(buffer);
    let result = flushed.and_then(|()| fs::rename(&staging, dir.join(name)));
    if result.is_err() {
        let _ = fs::remove_file(staging);
    }
    result
}

/// Les grandes listes sont sérialisées par référence, sans construire un
/// second arbre JSON pour le catalogue ou les favoris.
pub(crate) fn save_json<T: Serialize + ?Sized>(dir: &Path, file: &str, data: &T) -> io::Result<()> {
    replace_file(dir, file, |writer| {
        serde_json::to_writer(writer, data)?;
        Ok(())
    })
}
