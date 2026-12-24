use super::{validate, web};
use crate::process::{self, OnAbandon};
use crate::text::strip_markup;
use onerice_core::service::{Package, PackageDetails, PackageSource};
use serde_json::{Value, json};
use std::collections::HashSet;

const API: &str = "https://flathub.org/api/v2";
const REMOTE: &str = "flathub";

fn text(value: &Value, key: &str) -> Option<String> {
    value[key]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn parse_hits(document: &Value, installed: &HashSet<String>) -> Result<Vec<Package>, String> {
    let hits = document["hits"]
        .as_array()
        .ok_or_else(|| "Flathub returned an unexpected answer".to_owned())?;
    Ok(hits
        .iter()
        .filter_map(|hit| {
            let id = text(hit, "app_id")?;
            validate::application_id(&id).ok()?;
            Some(Package {
                source: PackageSource::Flathub,
                name: text(hit, "name").unwrap_or_else(|| id.clone()),
                version: String::new(),
                summary: text(hit, "summary").unwrap_or_default(),
                installed: installed.contains(&id),
                id,
            })
        })
        .collect())
}

fn parse_installations(output: &str) -> Vec<(&str, &str)> {
    output
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(id, installation)| (id.trim(), installation.trim()))
        .collect()
}

async fn list() -> Result<String, String> {
    process::checked(
        "flatpak",
        ["list", "--app", "--columns=application,installation"],
    )
    .await
}

async fn installed() -> HashSet<String> {
    let output = list().await.unwrap_or_default();
    parse_installations(&output)
        .into_iter()
        .map(|(id, _)| id.to_owned())
        .collect()
}

pub async fn browse() -> Result<Vec<Package>, String> {
    let url = format!("{API}/collection/popular?page=1&per_page=100");
    let (document, installed) = tokio::join!(web::fetch_json(&url, None), installed());
    parse_hits(&document?, &installed)
}

pub async fn search(query: &str) -> Result<Vec<Package>, String> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let url = format!("{API}/search");
    let body = json!({ "query": query.trim(), "filters": [] });
    let (document, installed) = tokio::join!(web::fetch_json(&url, Some(&body)), installed());
    parse_hits(&document?, &installed)
}

pub async fn details(mut package: Package) -> Result<PackageDetails, String> {
    let id = validate::application_id(&package.id)?;
    let url = format!("{API}/appstream/{id}");
    let (document, installed) = tokio::join!(web::fetch_json(&url, None), installed());
    let document = document?;
    package.installed = installed.contains(id);
    package.name = text(&document, "name").unwrap_or(package.name);
    package.summary = text(&document, "summary").unwrap_or(package.summary);
    if let Some(version) = document["releases"]
        .as_array()
        .and_then(|releases| releases.first())
        .and_then(|release| text(release, "version"))
    {
        package.version = version;
    }
    Ok(PackageDetails {
        description: text(&document, "description")
            .map_or_else(|| package.summary.clone(), |text| strip_markup(&text)),
        homepage: text(&document["urls"], "homepage").filter(|url| url.starts_with("http")),
        build_script: None,
        package,
    })
}

fn scope(installation: &str) -> Result<String, String> {
    match installation {
        "user" => Ok("--user".to_owned()),
        "system" => Ok("--system".to_owned()),
        other if validate::package_name(other).is_ok() => Ok(format!("--installation={other}")),
        _ => Err("Unknown Flatpak installation".to_owned()),
    }
}

fn install_scope(remotes: &str) -> Option<&'static str> {
    let scopes: Vec<_> = remotes
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(name, _)| name.trim() == REMOTE)
        .map(|(_, options)| options)
        .collect();
    let has = |scope| {
        scopes
            .iter()
            .any(|options| options.split(',').any(|option| option.trim() == scope))
    };
    if has("user") {
        Some("--user")
    } else if has("system") {
        Some("--system")
    } else {
        None
    }
}

pub async fn install(id: &str, progress: impl FnMut(String)) -> Result<(), String> {
    let id = validate::application_id(id)?;
    let remotes = process::checked("flatpak", ["remotes", "--columns=name,options"]).await?;
    let scope =
        install_scope(&remotes).ok_or_else(|| "Flathub is not set up in Flatpak".to_owned())?;
    let command = process::command(
        "flatpak",
        [
            "install",
            scope,
            "--app",
            "--noninteractive",
            "--assumeyes",
            "--",
            REMOTE,
            id,
        ],
    );
    process::run_job(command, "flatpak", OnAbandon::Terminate, progress).await
}

pub async fn remove(id: &str, progress: impl FnMut(String)) -> Result<(), String> {
    let id = validate::application_id(id)?;
    let output = list().await?;
    let installation = parse_installations(&output)
        .into_iter()
        .find(|(installed, _)| *installed == id)
        .map(|(_, installation)| scope(installation))
        .ok_or_else(|| format!("{id} is not installed"))??;
    let command = process::command(
        "flatpak",
        [
            "uninstall",
            &installation,
            "--app",
            "--noninteractive",
            "--assumeyes",
            "--",
            id,
        ],
    );
    process::run_job(command, "flatpak", OnAbandon::Terminate, progress).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_are_validated() {
        let document = json!({"hits": [
            {"app_id": "org.example.App", "name": "App", "summary": "Text"},
            {"app_id": "--user", "name": "Evil"},
            {"name": "No id"},
            7
        ]});
        let packages =
            parse_hits(&document, &HashSet::from(["org.example.App".to_owned()])).unwrap();
        assert_eq!(packages.len(), 1);
        assert!(packages[0].installed);
        assert!(parse_hits(&json!({"error": 1}), &HashSet::new()).is_err());
    }

    #[test]
    fn installations_and_remotes_are_selected() {
        assert_eq!(
            parse_installations("org.a.B\tuser\norg.c.D\tsystem\n"),
            [("org.a.B", "user"), ("org.c.D", "system")]
        );
        assert_eq!(
            install_scope("flathub\tsystem\nflathub\tuser\n"),
            Some("--user")
        );
        assert_eq!(
            install_scope("flathub\tsystem,filtered\nother\tuser\n"),
            Some("--system")
        );
        assert_eq!(install_scope("fedora\tsystem\n"), None);
        assert!(scope("-x").is_err());
    }
}
