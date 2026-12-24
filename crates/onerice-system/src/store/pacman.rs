use super::validate;
use crate::process::{self, OnAbandon};
use onerice_core::service::{Package, PackageDetails, PackageSource};
use std::collections::HashSet;

const CATALOGS: [&str; 3] = [
    "/usr/share/swcatalog/xml/core.xml.gz",
    "/usr/share/swcatalog/xml/extra.xml.gz",
    "/usr/share/swcatalog/xml/multilib.xml.gz",
];

fn parse_search(text: &str) -> Vec<Package> {
    let mut packages: Vec<Package> = Vec::new();
    for line in text.lines() {
        if line.starts_with(char::is_whitespace) {
            if let Some(package) = packages.last_mut()
                && package.summary.is_empty()
            {
                package.summary = line.trim().to_owned();
            }
            continue;
        }
        let mut words = line.split_whitespace();
        let (Some(name), Some(version)) = (
            words
                .next()
                .and_then(|word| word.split_once('/'))
                .map(|(_, name)| name),
            words.next(),
        ) else {
            continue;
        };
        if validate::package_name(name).is_err()
            || packages.last().is_some_and(|package| package.id == name)
        {
            continue;
        }
        packages.push(Package {
            source: PackageSource::Pacman,
            id: name.to_owned(),
            name: name.to_owned(),
            version: version.to_owned(),
            summary: String::new(),
            installed: line.contains("[installed"),
        });
    }
    packages
}

fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim_end() == name).then(|| value.trim())
    })
}

fn escape(term: &str) -> String {
    let mut escaped = String::with_capacity(term.len());
    for character in term.chars() {
        if "\\.+*?()|[]{}^$".contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn rank(packages: &mut [Package], query: &str) {
    let query = query.trim().to_lowercase();
    packages.sort_by_cached_key(|package| {
        let position = if package.id == query {
            0
        } else if package.id.starts_with(&query) {
            1
        } else if package.id.contains(&query) {
            2
        } else {
            3
        };
        (position, package.id.clone())
    });
}

pub async fn installed() -> Result<HashSet<String>, String> {
    Ok(process::checked("pacman", ["-Qq"])
        .await?
        .lines()
        .map(str::to_owned)
        .collect())
}

pub async fn search(query: &str) -> Result<Vec<Package>, String> {
    let terms: Vec<_> = query.split_whitespace().map(escape).collect();
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let arguments = ["-Ss".to_owned(), "--".to_owned()].into_iter().chain(terms);
    let output = process::output("pacman", arguments).await?;
    if !output.status.success() && !output.stderr.trim().is_empty() {
        return Err(process::failure_line(&output.stderr).unwrap_or_default());
    }
    let mut packages = parse_search(&output.stdout);
    rank(&mut packages, query);
    Ok(packages)
}

fn desktop_packages(catalog: &str) -> HashSet<&str> {
    let mut desktop = false;
    let mut names = HashSet::new();
    for line in catalog.lines().map(str::trim) {
        if line.starts_with("<component ") {
            desktop =
                line.contains("type=\"desktop-application\"") || line.contains("type=\"desktop\"");
        } else if desktop
            && let Some(name) = line
                .strip_prefix("<pkgname>")
                .and_then(|rest| rest.strip_suffix("</pkgname>"))
        {
            names.insert(name);
        }
    }
    names
}

pub async fn browse() -> Result<Vec<Package>, String> {
    let mut packages = parse_search(&process::checked("pacman", ["-Ss"]).await?);
    if packages.is_empty() {
        return Err("The package databases have not been downloaded yet".to_owned());
    }
    let present: Vec<_> = CATALOGS
        .into_iter()
        .filter(|path| std::path::Path::new(path).is_file())
        .collect();
    if !present.is_empty() {
        let arguments = ["-dc", "--"].into_iter().chain(present);
        let catalog = process::checked("gzip", arguments).await?;
        let names = desktop_packages(&catalog);
        if !names.is_empty() {
            packages.retain(|package| names.contains(package.id.as_str()));
        }
    }
    packages.sort_by(|left, right| left.id.cmp(&right.id));
    packages.dedup_by(|left, right| left.id == right.id);
    packages.shrink_to_fit();
    Ok(packages)
}

pub async fn details(mut package: Package) -> Result<PackageDetails, String> {
    let name = validate::package_name(&package.id)?.to_owned();
    let is_installed = process::output("pacman", ["-Qq", "--", &name])
        .await?
        .status
        .success();
    let text = match process::checked("pacman", ["-Si", "--", &name]).await {
        Ok(text) => text,
        Err(_) if is_installed => process::checked("pacman", ["-Qi", "--", &name]).await?,
        Err(reason) => return Err(reason),
    };
    let value = |name| {
        field(&text, name)
            .filter(|value| !value.is_empty() && *value != "None")
            .map(str::to_owned)
    };
    package.installed = is_installed;
    package.version = value("Version").unwrap_or(package.version);
    package.summary = value("Description").unwrap_or(package.summary);
    let extras: Vec<_> = ["Licenses", "Download Size", "Installed Size"]
        .into_iter()
        .filter_map(|name| value(name).map(|value| format!("{name}: {value}")))
        .collect();
    let mut description = package.summary.clone();
    if !extras.is_empty() {
        description = format!("{description}\n\n{}", extras.join("\n"));
    }
    Ok(PackageDetails {
        description,
        homepage: value("URL").filter(|url| url.starts_with("http")),
        build_script: None,
        package,
    })
}

fn pending_updates(text: &str) -> usize {
    text.lines()
        .filter(|line| !line.trim().is_empty() && !line.contains("[ignored]"))
        .count()
}

pub async fn refuse_partial_upgrade(targets: &[String]) -> Result<(), String> {
    let pending = pending_updates(&process::output("pacman", ["-Qu"]).await?.stdout);
    if pending > 0 {
        return Err(format!(
            "Update the system first: {pending} updates are pending and installing now would be a partial upgrade"
        ));
    }
    let arguments = ["-Sp", "--needed", "--print-format", "%n", "--"]
        .into_iter()
        .chain(targets.iter().map(String::as_str));
    let planned = process::checked("pacman", arguments).await?;
    let installed = installed().await?;
    match planned
        .lines()
        .map(str::trim)
        .find(|name| installed.contains(*name))
    {
        Some(name) => Err(format!(
            "Update the system first: this would upgrade only {name}"
        )),
        None => Ok(()),
    }
}

async fn privileged(arguments: Vec<String>, progress: impl FnMut(String)) -> Result<(), String> {
    let command = process::command("pkexec", ["pacman".to_owned()].into_iter().chain(arguments));
    process::run_job(command, "pkexec", OnAbandon::LeaveRunning, progress).await
}

pub async fn install(name: &str, progress: impl FnMut(String)) -> Result<(), String> {
    let name = validate::package_name(name)?.to_owned();
    if installed().await?.contains(&name) {
        return Err(format!("{name} is already installed"));
    }
    process::checked("pacman", ["-Si", "--", &name]).await?;
    refuse_partial_upgrade(std::slice::from_ref(&name)).await?;
    let arguments = ["-S", "--needed", "--noconfirm", "--", &name].map(str::to_owned);
    privileged(arguments.into(), progress).await
}

pub async fn install_dependencies(
    dependencies: Vec<String>,
    progress: impl FnMut(String),
) -> Result<(), String> {
    let arguments = ["-S", "--needed", "--noconfirm", "--asdeps", "--"]
        .map(str::to_owned)
        .into_iter()
        .chain(dependencies)
        .collect();
    privileged(arguments, progress).await
}

pub async fn install_file(path: &str, progress: impl FnMut(String)) -> Result<(), String> {
    let arguments = ["-U", "--noconfirm", "--", path].map(str::to_owned);
    privileged(arguments.into(), progress).await
}

pub async fn remove(name: &str, progress: impl FnMut(String)) -> Result<(), String> {
    let name = validate::package_name(name)?;
    if !installed().await?.contains(name) {
        return Err(format!("{name} is not installed"));
    }
    let arguments = ["-R", "--noconfirm", "--", name].map(str::to_owned);
    privileged(arguments.into(), progress).await
}

pub fn parse_owners(text: &str) -> Vec<(&str, &str)> {
    text.lines()
        .filter_map(|line| {
            let (path, owner) = line.split_once(" is owned by ")?;
            let name = owner.split_whitespace().next()?;
            validate::package_name(name).ok()?;
            Some((path, name))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_output_is_parsed() {
        let packages = parse_search(
            "extra/firefox 151.0-1 [installed: 150.0-1]\n    Fast, Private & Safe Web Browser\nextra/nano-syntax 1-1 (editors)\n    Highlighting\nbroken\nextra/--evil 1\n    x\n",
        );
        assert_eq!(packages.len(), 2);
        assert_eq!(packages[0].id, "firefox");
        assert!(packages[0].installed);
        assert_eq!(packages[0].summary, "Fast, Private & Safe Web Browser");
        assert_eq!(packages[1].version, "1-1");
        assert!(!packages[1].installed);
    }

    #[test]
    fn fields_owners_and_updates_are_parsed() {
        let text = "Name            : nano\nURL             : https://a.org:80/x\nDepends On      : None\n";
        assert_eq!(field(text, "URL"), Some("https://a.org:80/x"));
        assert_eq!(field(text, "Missing"), None);
        assert_eq!(
            parse_owners("/a b.desktop is owned by foo 1.0-1\nerror: No package owns /c\n"),
            [("/a b.desktop", "foo")]
        );
        assert_eq!(pending_updates("a 1 -> 2\nb 1 -> 2 [ignored]\n\n"), 1);
    }

    #[test]
    fn catalog_lists_desktop_applications_only() {
        let catalog = "<component type=\"desktop-application\">\n  <pkgname>acme</pkgname>\n</component>\n<component type=\"addon\">\n  <pkgname>plugin</pkgname>\n";
        assert_eq!(desktop_packages(catalog), HashSet::from(["acme"]));
    }

    #[test]
    fn exact_matches_come_first() {
        assert_eq!(escape("c++"), "c\\+\\+");
        let mut packages = parse_search("a/my-vim 1\n    x\na/vim-z 1\n    x\na/vim 1\n    x\n");
        rank(&mut packages, "Vim");
        let ids: Vec<_> = packages.iter().map(|package| package.id.as_str()).collect();
        assert_eq!(ids, ["vim", "vim-z", "my-vim"]);
    }
}
