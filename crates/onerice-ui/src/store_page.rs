use crate::context::{Context, PackageKey, Topic, package_key};
use crate::dialog::{Question, confirm};
use crate::glyph::Glyph;
use crate::widgets::{
    activity, button, clear, column, label, line, notice, paragraph, scroller, waiting,
};
use crate::{navigation, theme};
use gtk4::glib::{self, BoxedAnyObject};
use gtk4::prelude::*;
use gtk4::{
    Entry, GridView, Label, ListItem, ScrolledWindow, SignalListItemFactory, SingleSelection,
    Widget, gio,
};
use onerice_core::service::{
    Availability, Command, JobState, Package, PackageDetails, PackageSource,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

const SOURCES: [PackageSource; 3] = [
    PackageSource::Pacman,
    PackageSource::Flathub,
    PackageSource::Aur,
];

type Listing = HashMap<PackageSource, Availability<Vec<Package>>>;

fn source_title(source: PackageSource) -> &'static str {
    match source {
        PackageSource::Pacman => "Arch packages",
        PackageSource::Flathub => "Flathub",
        PackageSource::Aur => "AUR",
    }
}

#[derive(Clone)]
struct Detail {
    package: Package,
    loaded: Availability<PackageDetails>,
}

impl Detail {
    fn build_script(&self) -> Option<&str> {
        match &self.loaded {
            Availability::Ready(details) => details
                .build_script
                .as_deref()
                .filter(|script| !script.trim().is_empty()),
            _ => None,
        }
    }

    fn install_blocked(&self) -> Option<&'static str> {
        if self.package.installed
            || self.package.source != PackageSource::Aur
            || self.build_script().is_some()
        {
            return None;
        }
        Some(match self.loaded {
            Availability::Pending => {
                "The build script is loading. It must be shown before you install."
            }
            _ => "The build script is not available, so this package cannot be installed.",
        })
    }
}

pub struct StorePage {
    pub widget: Widget,
    context: Rc<Context>,
    source: Cell<PackageSource>,
    query: RefCell<String>,
    request: Cell<u64>,
    typing: Cell<u64>,
    browse: RefCell<Listing>,
    results: RefCell<Listing>,
    detail: RefCell<Option<Detail>>,
    targets: RefCell<HashMap<PackageKey, bool>>,
    shown: RefCell<Vec<Package>>,
    chips: gtk4::Box,
    status: gtk4::Box,
    store: gio::ListStore,
    grid: GridView,
    results_view: ScrolledWindow,
    detail_box: gtk4::Box,
}

fn package_of(item: &ListItem) -> Option<Package> {
    let object = item.item().and_downcast::<BoxedAnyObject>()?;
    let package = object.try_borrow::<Package>().ok()?;
    Some(package.clone())
}

fn build_factory() -> SignalListItemFactory {
    let factory = SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<ListItem>() else {
            return;
        };
        let cell = column(0);
        cell.add_css_class("cell");
        let heading = line(theme::SPACE_MEDIUM);
        let name = label("", &[]);
        name.set_hexpand(true);
        heading.append(&name);
        heading.append(&label("", &["muted", "small"]));
        cell.append(&heading);
        cell.append(&label("", &["muted", "small"]));
        navigation::activate_on_click(&cell, item);
        item.set_child(Some(&cell));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<ListItem>() else {
            return;
        };
        let (Some(package), Some(cell)) = (package_of(item), item.child()) else {
            return;
        };
        let heading = cell.first_child();
        let texts = [
            (
                heading.as_ref().and_then(WidgetExt::first_child),
                package.name.as_str(),
            ),
            (
                heading.as_ref().and_then(WidgetExt::last_child),
                if package.installed {
                    "Installed"
                } else {
                    package.version.as_str()
                },
            ),
            (cell.last_child(), package.summary.as_str()),
        ];
        for (widget, text) in texts {
            if let Some(label) = widget.and_downcast::<Label>() {
                label.set_text(text);
            }
        }
        item.set_accessible_label(&package.name);
    });
    factory
}

impl StorePage {
    pub fn new(context: &Rc<Context>) -> Rc<Self> {
        let store = gio::ListStore::new::<BoxedAnyObject>();
        let grid = GridView::new(
            Some(SingleSelection::new(Some(store.clone()))),
            Some(build_factory()),
        );
        grid.set_max_columns(1);
        grid.add_css_class("entries");
        grid.add_css_class("lines");
        let results_view = scroller(&grid);
        let entry = Entry::builder()
            .placeholder_text("Search every source")
            .hexpand(true)
            .build();
        crate::widgets::name_control(&entry, "Search every source");
        let chips = line(theme::SPACE_SMALL);
        let toolbar = line(theme::SPACE_MEDIUM);
        toolbar.append(&entry);
        toolbar.append(&chips);

        let status = column(0);
        let list = column(theme::SPACE_MEDIUM);
        list.set_hexpand(true);
        list.append(&status);
        list.append(&results_view);
        let detail_box = column(theme::SPACE_MEDIUM);
        detail_box.add_css_class("detail");
        let detail_view = scroller(&detail_box);
        detail_view.set_width_request(theme::STORE_DETAIL_WIDTH);
        detail_view.set_hexpand(false);
        let columns = line(theme::SPACE_LARGE);
        columns.append(&list);
        columns.append(&detail_view);
        let content = column(theme::SPACE_MEDIUM);
        content.set_margin_start(theme::SPACE_SMALL);
        content.set_margin_top(theme::SPACE_SMALL);
        content.append(&toolbar);
        content.append(&columns);

        let page = Rc::new(Self {
            widget: content.clone().upcast(),
            context: context.clone(),
            source: Cell::new(PackageSource::Pacman),
            query: RefCell::default(),
            request: Cell::new(0),
            typing: Cell::new(0),
            browse: RefCell::default(),
            results: RefCell::default(),
            detail: RefCell::default(),
            targets: RefCell::default(),
            shown: RefCell::default(),
            chips,
            status,
            store,
            grid,
            results_view,
            detail_box,
        });
        page.connect(&entry, &content);
        page.refresh_list();
        page.refresh_detail();
        page
    }

    fn connect(self: &Rc<Self>, entry: &Entry, content: &gtk4::Box) {
        let page = Rc::downgrade(self);
        entry.connect_changed(move |entry| {
            if let Some(page) = page.upgrade() {
                page.query_changed(entry.text().trim());
            }
        });
        let page = Rc::downgrade(self);
        entry.connect_activate(move |_| {
            if let Some(page) = page.upgrade() {
                navigation::grab(page.grid.upcast_ref());
            }
        });
        let page = Rc::downgrade(self);
        content.connect_map(move |_| {
            if let Some(page) = page.upgrade() {
                page.browse_if_needed();
            }
        });
        let page = Rc::downgrade(self);
        self.grid.connect_activate(move |_, position| {
            if let Some(page) = page.upgrade() {
                let package = page.shown.borrow().get(position as usize).cloned();
                if let Some(package) = package {
                    page.open_package(package);
                }
            }
        });
        let page = Rc::downgrade(self);
        self.context.subscribe(move |topic| {
            if let (Topic::Jobs, Some(page)) = (topic, page.upgrade()) {
                page.jobs_changed();
            }
        });
    }

    fn query_changed(self: &Rc<Self>, query: &str) {
        if *self.query.borrow() == query {
            return;
        }
        navigation::select_item(&self.grid, 0);
        self.query.replace(query.to_owned());
        let ticket = self.typing.get() + 1;
        self.typing.set(ticket);
        self.request.set(self.request.get() + 1);
        self.results.borrow_mut().clear();
        self.refresh_list();
        if query.is_empty() {
            return;
        }
        let page = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(theme::SEARCH_DELAY_MS), move || {
            if let Some(page) = page.upgrade()
                && page.typing.get() == ticket
            {
                page.context.send(Command::SearchPackages {
                    request: page.request.get(),
                    query: page.query.borrow().clone(),
                });
            }
        });
    }

    fn retry(self: &Rc<Self>) {
        if self.query.borrow().is_empty() {
            self.browse.borrow_mut().remove(&self.source.get());
            self.browse_if_needed();
        } else {
            self.request.set(self.request.get() + 1);
            self.results.borrow_mut().clear();
            self.context.send(Command::SearchPackages {
                request: self.request.get(),
                query: self.query.borrow().clone(),
            });
        }
        self.refresh_list();
    }

    fn browse_if_needed(&self) {
        let source = self.source.get();
        if self.query.borrow().is_empty() && !self.browse.borrow().contains_key(&source) {
            self.browse
                .borrow_mut()
                .insert(source, Availability::Pending);
            self.context.send(Command::BrowsePackages(source));
        }
    }

    pub fn browse_results(
        self: &Rc<Self>,
        source: PackageSource,
        packages: Result<Vec<Package>, String>,
    ) {
        self.browse
            .borrow_mut()
            .insert(source, availability(packages));
        self.refresh_list();
    }

    pub fn search_results(
        self: &Rc<Self>,
        request: u64,
        source: PackageSource,
        packages: Result<Vec<Package>, String>,
    ) {
        if request == self.request.get() {
            self.results
                .borrow_mut()
                .insert(source, availability(packages));
            self.refresh_list();
        }
    }

    pub fn package_loaded(
        self: &Rc<Self>,
        source: PackageSource,
        id: &str,
        result: Result<PackageDetails, String>,
    ) {
        let changed = match (&mut *self.detail.borrow_mut(), result) {
            (Some(detail), Ok(details))
                if detail.package.source == source && detail.package.id == id =>
            {
                detail.package = details.package.clone();
                detail.loaded = Availability::Ready(details);
                true
            }
            (Some(detail), Err(reason))
                if detail.package.source == source
                    && detail.package.id == id
                    && detail.loaded == Availability::Pending =>
            {
                detail.loaded = Availability::Unavailable(reason);
                true
            }
            _ => false,
        };
        if changed {
            self.refresh_detail();
            if navigation::current_focus(self.detail_box.upcast_ref()).is_some() {
                navigation::focus_first(self.detail_box.upcast_ref());
            }
        }
    }

    fn open_package(self: &Rc<Self>, package: Package) {
        self.detail.replace(Some(Detail {
            package: package.clone(),
            loaded: Availability::Pending,
        }));
        self.context.send(Command::LoadPackage(package));
        self.refresh_detail();
        navigation::focus_first(self.detail_box.upcast_ref());
    }

    pub fn go_back(&self) -> bool {
        navigation::current_focus(self.detail_box.upcast_ref()).is_some()
            && navigation::grab(self.grid.upcast_ref())
    }

    fn jobs_changed(self: &Rc<Self>) {
        let finished: Vec<(PackageKey, bool)> = {
            let jobs = self.context.jobs.borrow();
            let mut targets = self.targets.borrow_mut();
            let finished: Vec<(PackageKey, bool)> = targets
                .iter()
                .filter(|(key, _)| jobs.get(*key) == Some(&JobState::Succeeded))
                .map(|(key, installed)| (key.clone(), *installed))
                .collect();
            targets.retain(|key, _| {
                !matches!(
                    jobs.get(key),
                    Some(JobState::Succeeded | JobState::Failed(_))
                )
            });
            finished
        };
        for (key, installed) in &finished {
            for listing in [&self.browse, &self.results] {
                for packages in listing.borrow_mut().values_mut() {
                    if let Availability::Ready(packages) = packages {
                        for package in packages {
                            if package_key(package) == *key {
                                package.installed = *installed;
                            }
                        }
                    }
                }
            }
            if let Some(detail) = &mut *self.detail.borrow_mut()
                && package_key(&detail.package) == *key
            {
                detail.package.installed = *installed;
            }
        }
        if !finished.is_empty() {
            self.context.send(Command::RefreshLibrary);
            self.refresh_list();
        }
        self.refresh_detail();
    }

    fn count(&self, source: PackageSource) -> Option<usize> {
        match self.results.borrow().get(&source) {
            Some(Availability::Ready(packages)) if !self.query.borrow().is_empty() => {
                Some(packages.len())
            }
            _ => None,
        }
    }

    fn refresh_chips(self: &Rc<Self>) {
        navigation::rebuild_keeping_focus(&self.chips, || {
            clear(&self.chips);
            for source in SOURCES {
                let title = match self.count(source) {
                    Some(count) => format!("{} ({count})", source_title(source)),
                    None => source_title(source).to_owned(),
                };
                let page = Rc::downgrade(self);
                let chip = button(&title, &["chip"], move || {
                    if let Some(page) = page.upgrade() {
                        page.source.set(source);
                        navigation::select_item(&page.grid, 0);
                        page.browse_if_needed();
                        page.refresh_list();
                    }
                });
                chip.set_widget_name(source_title(source));
                if source == self.source.get() {
                    chip.add_css_class("selected");
                }
                self.chips.append(&chip);
            }
        });
    }

    fn refresh_list(self: &Rc<Self>) {
        self.refresh_chips();
        let searching = !self.query.borrow().is_empty();
        let listing = if searching {
            &self.results
        } else {
            &self.browse
        };
        let current = listing
            .borrow()
            .get(&self.source.get())
            .cloned()
            .unwrap_or(Availability::Pending);
        navigation::rebuild_keeping_focus(&self.status, || {
            clear(&self.status);
            match &current {
                Availability::Pending => self.status.append(&waiting(if searching {
                    "Searching"
                } else {
                    "Loading packages"
                })),
                Availability::Unavailable(reason) => {
                    let page = Rc::downgrade(self);
                    let explanation = column(theme::SPACE_MEDIUM);
                    explanation.append(&notice(Glyph::Store, reason));
                    let retry = button("Try again", &[], move || {
                        if let Some(page) = page.upgrade() {
                            page.retry();
                        }
                    });
                    retry.set_halign(gtk4::Align::Start);
                    explanation.append(&retry);
                    self.status.append(&explanation);
                }
                Availability::Ready(packages) if packages.is_empty() => {
                    self.status.append(&notice(
                        Glyph::Store,
                        if searching {
                            "No package here matches your search."
                        } else {
                            "This source has nothing to show."
                        },
                    ));
                }
                Availability::Ready(_) => {}
            }
        });
        let packages = match current {
            Availability::Ready(packages) => packages,
            _ => Vec::new(),
        };
        self.results_view.set_visible(!packages.is_empty());
        if *self.shown.borrow() == packages {
            return;
        }
        let focused = navigation::current_focus(self.grid.upcast_ref()).is_some();
        let position = navigation::selected_position(&self.grid);
        let objects: Vec<BoxedAnyObject> =
            packages.iter().cloned().map(BoxedAnyObject::new).collect();
        self.store.splice(0, self.store.n_items(), &objects);
        self.shown.replace(packages);
        let target = position.min(self.store.n_items().saturating_sub(1));
        navigation::select_item(&self.grid, target);
        if focused && !navigation::focus_item(&self.grid, target) {
            navigation::focus_first(self.chips.upcast_ref());
        }
    }

    fn request_change(self: &Rc<Self>, detail: &Detail) {
        let package = detail.package.clone();
        let page = self.clone();
        if package.installed {
            confirm(
                &self.context,
                Question {
                    title: &format!("Remove {}?", package.name),
                    explanation: "Other software that depends on it may stop working.",
                    evidence: None,
                    accept: "Remove",
                    destructive: true,
                },
                move || page.start(Command::RemovePackage(package.clone()), &package, false),
            );
            return;
        }
        let evidence = match (package.source, detail.build_script()) {
            (PackageSource::Aur, None) => return,
            (PackageSource::Aur, Some(script)) => Some(script_view(script)),
            _ => None,
        };
        let explanation = if evidence.is_some() {
            "AUR packages are made by other users and are not checked by Arch. This script runs on your computer. Read it before you install."
        } else {
            package.summary.as_str()
        };
        confirm(
            &self.context,
            Question {
                title: &format!("Install {}?", package.name),
                explanation,
                evidence,
                accept: "Install",
                destructive: false,
            },
            {
                let package = package.clone();
                move || page.start(Command::InstallPackage(package.clone()), &package, true)
            },
        );
    }

    fn start(self: &Rc<Self>, command: Command, package: &Package, installed: bool) {
        let key = package_key(package);
        self.targets.borrow_mut().insert(key.clone(), installed);
        self.context.jobs.borrow_mut().insert(
            key,
            JobState::Running(if installed {
                "Starting the installation".to_owned()
            } else {
                "Starting the removal".to_owned()
            }),
        );
        self.context.send(command);
        self.context.publish(Topic::Jobs);
    }

    fn refresh_detail(self: &Rc<Self>) {
        navigation::rebuild_keeping_focus(&self.detail_box, || {
            clear(&self.detail_box);
            let detail = self.detail.borrow().clone();
            match detail {
                Some(detail) => self.fill_detail(&detail),
                None => self.detail_box.append(&paragraph(
                    "Choose a package to see what it does.",
                    &["muted"],
                )),
            }
        });
    }

    fn fill_detail(self: &Rc<Self>, detail: &Detail) {
        let package = &detail.package;
        self.detail_box
            .append(&paragraph(&package.name, &["panel-title"]));
        let version = if package.version.is_empty() {
            source_title(package.source).to_owned()
        } else {
            format!("{}, {}", source_title(package.source), package.version)
        };
        self.detail_box.append(&label(&version, &["muted"]));

        let job = self
            .context
            .jobs
            .borrow()
            .get(&package_key(package))
            .cloned();
        let running = matches!(job, Some(JobState::Running(_)));
        let blocked = detail.install_blocked();
        let page = Rc::downgrade(self);
        let action = button(
            if package.installed {
                "Remove"
            } else if package.source == PackageSource::Aur {
                "Review and install"
            } else {
                "Install"
            },
            &[if package.installed {
                "danger"
            } else {
                "primary"
            }],
            move || {
                if let Some(page) = page.upgrade() {
                    let detail = page.detail.borrow().clone();
                    if let Some(detail) = detail {
                        page.request_change(&detail);
                    }
                }
            },
        );
        action.set_sensitive(!running && blocked.is_none());
        action.set_widget_name("package-action");
        let page = Rc::downgrade(self);
        let close = button("Back to list", &[], move || {
            if let Some(page) = page.upgrade() {
                navigation::grab(page.grid.upcast_ref());
            }
        });
        let actions = line(theme::SPACE_MEDIUM);
        actions.append(&action);
        actions.append(&close);
        self.detail_box.append(&actions);
        match job {
            Some(JobState::Running(step)) => {
                let progress = line(theme::SPACE_MEDIUM);
                progress.append(&activity());
                progress.append(&paragraph(&step, &["muted"]));
                self.detail_box.append(&progress);
            }
            Some(JobState::Failed(reason)) => {
                self.detail_box
                    .append(&paragraph(&reason, &["danger-text"]));
            }
            Some(JobState::Succeeded) => self.detail_box.append(&label(
                if package.installed {
                    "Installed"
                } else {
                    "Removed"
                },
                &[],
            )),
            None => {}
        }
        if let Some(reason) = blocked {
            self.detail_box.append(&paragraph(reason, &["muted"]));
        }
        match &detail.loaded {
            Availability::Pending => {
                self.detail_box.append(&paragraph(&package.summary, &[]));
                self.detail_box.append(&activity());
            }
            Availability::Unavailable(reason) => {
                self.detail_box.append(&paragraph(&package.summary, &[]));
                self.detail_box.append(&paragraph(reason, &["muted"]));
            }
            Availability::Ready(details) => {
                let description = if details.description.is_empty() {
                    &package.summary
                } else {
                    &details.description
                };
                self.detail_box.append(&paragraph(description, &[]));
                if let Some(homepage) = &details.homepage {
                    self.detail_box
                        .append(&paragraph(homepage, &["muted", "small"]));
                }
            }
        }
    }
}

fn availability(packages: Result<Vec<Package>, String>) -> Availability<Vec<Package>> {
    match packages {
        Ok(packages) => Availability::Ready(packages),
        Err(reason) => Availability::Unavailable(reason),
    }
}

fn script_view(script: &str) -> Widget {
    let text = Label::new(Some(script));
    text.add_css_class("script-text");
    text.set_xalign(0.0);
    text.set_yalign(0.0);
    let view = ScrolledWindow::builder()
        .focusable(true)
        .child(&text)
        .build();
    view.add_css_class("script");
    view.set_size_request(-1, crate::widgets::fitting_height(theme::REVIEW_HEIGHT));
    crate::widgets::name_control(&view, "Build script");
    view.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detail(source: PackageSource, loaded: Availability<Option<&str>>) -> Detail {
        let package = Package {
            source,
            id: "sample".to_owned(),
            name: "sample".to_owned(),
            version: "1".to_owned(),
            summary: String::new(),
            installed: false,
        };
        Detail {
            package: package.clone(),
            loaded: match loaded {
                Availability::Pending => Availability::Pending,
                Availability::Unavailable(reason) => Availability::Unavailable(reason),
                Availability::Ready(script) => Availability::Ready(PackageDetails {
                    package,
                    description: String::new(),
                    homepage: None,
                    build_script: script.map(str::to_owned),
                }),
            },
        }
    }

    #[test]
    fn aur_installs_need_a_visible_build_script() {
        let aur = PackageSource::Aur;
        assert!(
            detail(aur, Availability::Pending)
                .install_blocked()
                .is_some()
        );
        assert!(
            detail(aur, Availability::Ready(None))
                .install_blocked()
                .is_some()
        );
        assert!(
            detail(aur, Availability::Ready(Some(" \n")))
                .install_blocked()
                .is_some()
        );
        assert!(
            detail(aur, Availability::Unavailable("offline".to_owned()))
                .install_blocked()
                .is_some()
        );
        assert!(
            detail(aur, Availability::Ready(Some("pkgname=sample")))
                .install_blocked()
                .is_none()
        );
        assert!(
            detail(PackageSource::Pacman, Availability::Pending)
                .install_blocked()
                .is_none()
        );
    }
}
