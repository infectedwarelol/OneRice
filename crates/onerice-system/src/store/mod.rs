mod aur;
mod flathub;
pub mod pacman;
pub mod validate;
mod web;

use crate::events::Events;
use aur::Reviewed;
use onerice_core::service::{Command, Event, JobState, Package, PackageDetails, PackageSource};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinSet;

const SOURCES: [PackageSource; 3] = [
    PackageSource::Pacman,
    PackageSource::Flathub,
    PackageSource::Aur,
];

type Reviews = Arc<Mutex<HashMap<String, Reviewed>>>;

async fn browse(source: PackageSource) -> Result<Vec<Package>, String> {
    match source {
        PackageSource::Pacman => pacman::browse().await,
        PackageSource::Flathub => flathub::browse().await,
        PackageSource::Aur => aur::browse().await,
    }
}

async fn search(source: PackageSource, query: &str) -> Result<Vec<Package>, String> {
    match source {
        PackageSource::Pacman => pacman::search(query).await,
        PackageSource::Flathub => flathub::search(query).await,
        PackageSource::Aur => aur::search(query).await,
    }
}

async fn load(package: Package, serial: u64, reviews: &Reviews) -> Result<PackageDetails, String> {
    match package.source {
        PackageSource::Pacman => pacman::details(package).await,
        PackageSource::Flathub => flathub::details(package).await,
        PackageSource::Aur => {
            let id = package.id.clone();
            let (details, reviewed) = aur::details(package, serial).await?;
            let previous = reviews
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(id, reviewed);
            if let Some(previous) = previous {
                aur::discard(&previous);
            }
            Ok(details)
        }
    }
}

enum Job {
    Install(Package, Option<Reviewed>),
    Remove(Package),
}

async fn perform(job: &Job, progress: impl FnMut(String)) -> Result<(), String> {
    match job {
        Job::Install(package, reviewed) => match package.source {
            PackageSource::Pacman => pacman::install(&package.id, progress).await,
            PackageSource::Flathub => flathub::install(&package.id, progress).await,
            PackageSource::Aur => {
                let reviewed = reviewed
                    .as_ref()
                    .ok_or_else(|| "Open the package and read its build script first".to_owned())?;
                let result = aur::install(&package.id, reviewed, progress).await;
                aur::discard(reviewed);
                result
            }
        },
        Job::Remove(package) => match package.source {
            PackageSource::Pacman | PackageSource::Aur => {
                pacman::remove(&package.id, progress).await
            }
            PackageSource::Flathub => flathub::remove(&package.id, progress).await,
        },
    }
}

async fn work(mut jobs: UnboundedReceiver<Job>, events: Events) {
    while let Some(job) = jobs.recv().await {
        let (Job::Install(package, _) | Job::Remove(package)) = &job;
        let report = |state| {
            events.send(Event::PackageJob {
                package: package.clone(),
                state,
            });
        };
        report(JobState::Running("Preparing".to_owned()));
        let result = perform(&job, |line| report(JobState::Running(line))).await;
        report(match result {
            Ok(()) => JobState::Succeeded,
            Err(reason) => JobState::Failed(reason),
        });
    }
}

fn enqueue(jobs: &UnboundedSender<Job>, job: Job, events: &Events) {
    let (Job::Install(package, _) | Job::Remove(package)) = &job;
    events.send(Event::PackageJob {
        package: package.clone(),
        state: JobState::Running("Waiting".to_owned()),
    });
    let _ = jobs.send(job);
}

pub async fn run(mut commands: UnboundedReceiver<Command>, events: Events) {
    aur::clear_cache();
    let reviews = Reviews::default();
    let mut serial = 0u64;
    let (jobs, queue) = unbounded_channel();
    let mut tasks = JoinSet::new();
    let mut searches = JoinSet::new();
    tasks.spawn(work(queue, events.clone()));
    loop {
        let command = tokio::select! {
            command = commands.recv() => command,
            Some(_) = tasks.join_next() => continue,
            Some(_) = searches.join_next() => continue,
        };
        let Some(command) = command else {
            return;
        };
        let events = events.clone();
        match command {
            Command::BrowsePackages(source) => {
                tasks.spawn(async move {
                    let packages = browse(source).await;
                    events.send(Event::BrowseResults { source, packages });
                });
            }
            Command::SearchPackages { request, query } => {
                searches.abort_all();
                for source in SOURCES {
                    let events = events.clone();
                    let query = query.clone();
                    searches.spawn(async move {
                        let packages = search(source, &query).await;
                        events.send(Event::SearchResults {
                            request,
                            source,
                            packages,
                        });
                    });
                }
            }
            Command::LoadPackage(package) => {
                serial += 1;
                let reviews = reviews.clone();
                tasks.spawn(async move {
                    let (source, id) = (package.source, package.id.clone());
                    let details = load(package, serial, &reviews).await;
                    events.send(Event::PackageLoaded {
                        source,
                        id,
                        details,
                    });
                });
            }
            Command::InstallPackage(package) => {
                let reviewed = (package.source == PackageSource::Aur)
                    .then(|| {
                        reviews
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .remove(&package.id)
                    })
                    .flatten();
                enqueue(&jobs, Job::Install(package, reviewed), &events);
            }
            Command::RemovePackage(package) => enqueue(&jobs, Job::Remove(package), &events),
            _ => {}
        }
    }
}
