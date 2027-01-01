use crate::SqliteStore;
use std::path::Path;

/// Creates or opens a local SQLite file and applies the native schema.
pub async fn initialize_local_database(
    directory: &Path,
) -> Result<String, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(directory)?;
    let path = directory.canonicalize()?.join("betterace.sqlite3");
    let path = path.to_str().ok_or("SQLite path must be UTF-8")?;
    let mut encoded = String::new();
    for byte in path.bytes() {
        use std::fmt::Write;
        if byte.is_ascii_alphanumeric() || b"-._~/:".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            write!(encoded, "%{byte:02X}")?;
        }
    }
    let url = format!("sqlite://{encoded}");
    let store = SqliteStore::connect(&url, 1).await?;
    store.migrate().await?;
    store.close().await;
    Ok(url)
}
