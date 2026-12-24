use std::env;
use std::path::PathBuf;

fn base(variable: &str, fallback: &str) -> PathBuf {
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("HOME").unwrap_or_else(|| "/".into())).join(fallback)
        })
        .join("onerice")
}

pub fn config_file() -> PathBuf {
    base("XDG_CONFIG_HOME", ".config").join("config.toml")
}

pub fn state_file() -> PathBuf {
    base("XDG_STATE_HOME", ".local/state").join("state.toml")
}

pub fn socket_file() -> Option<PathBuf> {
    env::var_os("XDG_RUNTIME_DIR").map(|directory| PathBuf::from(directory).join("onerice.sock"))
}
