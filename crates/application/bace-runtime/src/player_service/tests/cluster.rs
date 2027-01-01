pub(crate) struct Cluster {
    directory: tempfile::TempDir,
}
impl Cluster {
    pub(crate) fn start() -> Self {
        Self {
            directory: tempfile::tempdir().unwrap(),
        }
    }
    pub(crate) fn url(&self) -> String {
        format!(
            "sqlite://{}/betterace.sqlite3",
            self.directory.path().display()
        )
    }
}
