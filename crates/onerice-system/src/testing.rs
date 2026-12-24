use std::path::PathBuf;

pub fn directory(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("onerice-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}
