use super::{pacman, validate, web};
use crate::process::{self, OnAbandon};
use crate::text::percent_encode;
use onerice_core::service::{Package, PackageDetails, PackageSource};
use serde::Deserialize;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use tokio::process::Command;

const SITE: &str = "https://aur.archlinux.org";
const RESULT_LIMIT: usize = 200;

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    results: Vec<Entry>,
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Entry {
    name: String,
    package_base: String,
    version: String,
    description: Option<String>,
    #[serde(rename = "URL")]
    url: Option<String>,
    #[serde(default)]
    popularity: f64,
    #[serde(default)]
    num_votes: u64,
    maintainer: Option<String>,
    out_of_date: Option<u64>,
}

impl Entry {
    fn package(&self, installed: &HashSet<String>) -> Package {
        Package {
            source: PackageSource::Aur,
            id: self.name.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            summary: self.description.clone().unwrap_or_default(),
            installed: installed.contains(&self.name),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewed {
    directory: PathBuf,
    commit: String,
}

fn parse_answer(text: &str) -> Result<Vec<Entry>, String> {
    let answer: Answer = serde_json::from_str(text)
        .map_err(|_| "The AUR returned an unexpected answer".to_owned())?;
    if let Some(error) = answer.error {
        return Err(error);
    }
    Ok(answer
        .results
        .into_iter()
        .filter(|entry| {
            validate::package_name(&entry.name).is_ok()
                && validate::package_name(&entry.package_base).is_ok()
        })
        .collect())
}

async fn information(names: &[String]) -> Result<Vec<Entry>, String> {
    let arguments: Vec<_> = names
        .iter()
        .map(|name| format!("arg%5B%5D={}", percent_encode(name)))
        .collect();
    parse_answer(&web::fetch(&format!("{SITE}/rpc/v5/info?{}", arguments.join("&")), None).await?)
}

fn listed_names(page: &str) -> Vec<String> {
    let mut names = Vec::new();
    for part in page.split("href=\"/packages/").skip(1) {
        let Some((name, _)) = part.split_once('"') else {
            continue;
        };
        if validate::package_name(name).is_ok() && !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    names
}

pub async fn browse() -> Result<Vec<Package>, String> {
    let url = format!("{SITE}/packages?O=0&PP=100&SB=p&SO=d");
    let (page, installed) = tokio::join!(web::fetch(&url, None), pacman::installed());
    let names = listed_names(&page?);
    if names.is_empty() {
        return Err("The AUR returned an unexpected answer".to_owned());
    }
    let entries = information(&names).await?;
    let installed = installed.unwrap_or_default();
    Ok(names
        .iter()
        .filter_map(|name| entries.iter().find(|entry| entry.name == *name))
        .map(|entry| entry.package(&installed))
        .collect())
}

pub async fn search(query: &str) -> Result<Vec<Package>, String> {
    let query = query.trim().to_lowercase();
    if query.len() < 2 {
        return Ok(Vec::new());
    }
    let url = format!(
        "{SITE}/rpc/v5/search/{}?by=name-desc",
        percent_encode(&query)
    );
    let (answer, installed) = tokio::join!(web::fetch(&url, None), pacman::installed());
    let mut entries = parse_answer(&answer?)?;
    entries.sort_by(|left, right| {
        (right.name == query)
            .cmp(&(left.name == query))
            .then(right.popularity.total_cmp(&left.popularity))
            .then_with(|| left.name.cmp(&right.name))
    });
    entries.truncate(RESULT_LIMIT);
    let installed = installed.unwrap_or_default();
    Ok(entries
        .iter()
        .map(|entry| entry.package(&installed))
        .collect())
}

fn cache_directory() -> Result<PathBuf, String> {
    let absolute = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    absolute("XDG_CACHE_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".cache")))
        .map(|cache| cache.join("onerice/aur"))
        .ok_or_else(|| "The home directory is unknown".to_owned())
}

pub fn clear_cache() {
    if let Ok(directory) = cache_directory() {
        let _ = fs::remove_dir_all(directory);
    }
}

fn describe(error: io::Error) -> String {
    format!("Could not prepare the build directory: {error}")
}

fn git<'a>(arguments: impl IntoIterator<Item = &'a str>) -> Command {
    let mut command = process::command(
        "git",
        [
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.allow=never",
            "-c",
            "protocol.https.allow=always",
        ],
    );
    command
        .args(arguments)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_HTTP_USER_AGENT", "onerice")
        .kill_on_drop(true);
    command
}

async fn git_output<'a>(arguments: impl IntoIterator<Item = &'a str>) -> Result<String, String> {
    let output = git(arguments)
        .output()
        .await
        .map_err(|error| process::missing("git", &error))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(
            process::failure_line(&String::from_utf8_lossy(&output.stderr))
                .unwrap_or_else(|| "git failed".to_owned()),
        )
    }
}

fn text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| "The cache directory has an unsupported name".to_owned())
}

pub async fn details(
    mut package: Package,
    serial: u64,
) -> Result<(PackageDetails, Reviewed), String> {
    let name = validate::package_name(&package.id)?.to_owned();
    let entry = information(std::slice::from_ref(&name))
        .await?
        .into_iter()
        .find(|entry| entry.name == name)
        .ok_or_else(|| format!("{name} is not in the AUR"))?;
    let root = cache_directory()?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&root)
        .map_err(describe)?;
    let directory = root.join(format!("{}-{serial}", entry.package_base));
    let _ = fs::remove_dir_all(&directory);
    let url = format!("{SITE}/{}.git", entry.package_base);
    git_output([
        "clone",
        "--quiet",
        "--depth",
        "1",
        "--",
        &url,
        text(&directory)?,
    ])
    .await?;
    let location = text(&directory)?;
    let commit = git_output(["-C", location, "rev-parse", "HEAD"])
        .await?
        .trim()
        .to_owned();
    let build_script = git_output(["-C", location, "show", "HEAD:PKGBUILD"])
        .await
        .map_err(|_| format!("{name} has no build script"))?;
    package.installed = process::output("pacman", ["-Qq", "--", &name])
        .await
        .is_ok_and(|output| output.status.success());
    package.version.clone_from(&entry.version);
    package.summary = entry.description.clone().unwrap_or_default();
    let mut description = format!(
        "{}\n\nMaintainer: {}\nVotes: {}\nRevision: {}",
        package.summary,
        entry.maintainer.as_deref().unwrap_or("none"),
        entry.num_votes,
        commit.get(..12).unwrap_or(&commit)
    );
    if entry.out_of_date.is_some() {
        description.push_str("\nThis package is marked as out of date");
    }
    let details = PackageDetails {
        package,
        description: description.trim_start().to_owned(),
        homepage: entry.url.filter(|url| url.starts_with("http")),
        build_script: Some(build_script),
    };
    Ok((details, Reviewed { directory, commit }))
}

pub fn discard(reviewed: &Reviewed) {
    let _ = fs::remove_dir_all(&reviewed.directory);
}

fn dependencies(source_info: &str, name: &str, architecture: &str) -> Result<Vec<String>, String> {
    let mut selected = true;
    let mut values = Vec::new();
    for line in source_info.lines().map(str::trim) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "pkgbase" => selected = true,
            "pkgname" => selected = value == name,
            _ if selected => {
                let (kind, suffix) = match key.split_once('_') {
                    Some((kind, suffix)) => (kind, Some(suffix)),
                    None => (key, None),
                };
                if !matches!(kind, "depends" | "makedepends" | "checkdepends")
                    || suffix.is_some_and(|suffix| suffix != architecture)
                {
                    continue;
                }
                if !value.is_empty() {
                    values.push(value);
                }
            }
            _ => {}
        }
    }
    let mut result = Vec::new();
    for value in values {
        let value = validate::dependency(value)?.to_owned();
        if !result.contains(&value) {
            result.push(value);
        }
    }
    result.sort();
    Ok(result)
}

async fn missing_dependencies(dependencies: &[String]) -> Result<Vec<String>, String> {
    if dependencies.is_empty() {
        return Ok(Vec::new());
    }
    let arguments = ["-T", "--"]
        .into_iter()
        .chain(dependencies.iter().map(String::as_str));
    let output = process::output("pacman", arguments).await?;
    match output.status.code() {
        Some(0) => Ok(Vec::new()),
        Some(127) => Ok(output
            .stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()),
        _ => Err(process::failure_line(&output.stderr)
            .unwrap_or_else(|| "Could not check the dependencies".to_owned())),
    }
}

async fn ensure_available(dependencies: &[String]) -> Result<(), String> {
    let mut absent = Vec::new();
    for dependency in dependencies {
        let output =
            process::output("pacman", ["-Sp", "--print-format", "%n", "--", dependency]).await?;
        if !output.status.success() {
            absent.push(dependency.as_str());
        }
    }
    if absent.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Install these AUR packages first: {}",
            absent.join(", ")
        ))
    }
}

fn package_file<'a>(list: &'a str, name: &str) -> Option<&'a str> {
    list.lines().map(str::trim).find(|line| {
        let Some(file) = line.rsplit('/').next() else {
            return false;
        };
        let mut parts = file.rsplitn(4, '-');
        line.starts_with('/') && parts.nth(3) == Some(name)
    })
}

fn makepkg(directory: &Path, arguments: &[&str]) -> Command {
    let mut command = process::command("makepkg", arguments);
    command
        .current_dir(directory)
        .env("PKGDEST", directory.join("onerice-packages"))
        .env("SRCDEST", directory)
        .env("BUILDDIR", directory)
        .env("GIT_TERMINAL_PROMPT", "0")
        .kill_on_drop(true);
    command
}

pub async fn install(
    name: &str,
    reviewed: &Reviewed,
    mut progress: impl FnMut(String),
) -> Result<(), String> {
    let name = validate::package_name(name)?;
    if rustix::process::geteuid().is_root() {
        return Err("AUR packages are never built as root".to_owned());
    }
    if pacman::installed().await?.contains(name) {
        return Err(format!("{name} is already installed"));
    }
    let location = text(&reviewed.directory)?;
    let commit = git_output(["-C", location, "rev-parse", "HEAD"]).await?;
    let changes = git_output(["-C", location, "status", "--porcelain", "--ignored"]).await?;
    if commit.trim() != reviewed.commit || !changes.trim().is_empty() {
        return Err(
            "The build files changed since they were shown, open the package again".to_owned(),
        );
    }
    let source_info = git_output(["-C", location, "show", "HEAD:.SRCINFO"])
        .await
        .map_err(|_| format!("{name} has no dependency information"))?;
    let missing =
        missing_dependencies(&dependencies(&source_info, name, std::env::consts::ARCH)?).await?;
    if !missing.is_empty() {
        ensure_available(&missing).await?;
        pacman::refuse_partial_upgrade(&missing).await?;
        progress(format!("Installing {} dependencies", missing.len()));
        pacman::install_dependencies(missing, &mut progress).await?;
    }
    let output = reviewed.directory.join("onerice-packages");
    fs::create_dir_all(&output).map_err(describe)?;
    progress("Building".to_owned());
    process::run_job(
        makepkg(&reviewed.directory, &["--noconfirm", "--nocolor"]),
        "makepkg",
        OnAbandon::Terminate,
        &mut progress,
    )
    .await?;
    let list = makepkg(&reviewed.directory, &["--packagelist"])
        .output()
        .await
        .map_err(|error| process::missing("makepkg", &error))?;
    let list = String::from_utf8_lossy(&list.stdout).into_owned();
    let file = package_file(&list, name)
        .filter(|file| Path::new(file).is_file())
        .ok_or_else(|| format!("The build did not produce {name}"))?;
    progress("Installing".to_owned());
    pacman::install_file(file, progress).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_parsed_and_validated() {
        let entries = parse_answer(
            r#"{"resultcount":2,"results":[
            {"Name":"yay-bin","PackageBase":"yay-bin","Version":"13.1.1-1","Description":null,"URL":null,"Popularity":2.5,"NumVotes":3,"Maintainer":null,"OutOfDate":null},
            {"Name":"--evil","PackageBase":"x","Version":"1"},
            {"Name":"ok","PackageBase":"../x","Version":"1"}]}"#,
        )
        .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].package(&HashSet::new()).id, "yay-bin");
        assert_eq!(
            parse_answer(r#"{"error":"Too many package results.","results":[]}"#).err(),
            Some("Too many package results.".to_owned())
        );
        assert!(parse_answer("<html>").is_err());
        assert_eq!(
            listed_names(
                "<a href=\"/packages/paru\"><a href=\"/packages/?O=50\"><a href=\"/packages/paru\"><a href=\"/packages/yay\">"
            ),
            ["paru", "yay"]
        );
    }

    #[test]
    fn dependencies_follow_the_selected_package() {
        let source_info = "pkgbase = demo\n\tpkgver = 1\n\tmakedepends = cmake\n\tdepends = glibc>=2\n\tdepends_x86_64 = lib32-glibc\n\tdepends_aarch64 = other\n\tsource = a=b\n\npkgname = demo\n\tdepends = qt6-base\n\npkgname = demo-docs\n\tdepends = doxygen\n";
        assert_eq!(
            dependencies(source_info, "demo", "x86_64").unwrap(),
            ["cmake", "glibc>=2", "lib32-glibc", "qt6-base"]
        );
        assert!(dependencies("depends = --root=/x", "demo", "x86_64").is_err());
    }

    #[test]
    fn package_file_matches_the_exact_name() {
        let list = "/b/demo-debug-1.0-1-x86_64.pkg.tar.zst\n/b/demo-docs-1.0-1-any.pkg.tar.zst\n/b/demo-1:1.0-1-x86_64.pkg.tar.zst\n";
        assert_eq!(
            package_file(list, "demo"),
            Some("/b/demo-1:1.0-1-x86_64.pkg.tar.zst")
        );
        assert_eq!(package_file(list, "other"), None);
    }
}
