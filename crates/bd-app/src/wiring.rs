//! UI callbacks.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use bd_core::accounts::{Account, SERVICES};
use bd_core::grabber::LinkStatus;
use bd_core::links::extract_links;
use bd_core::task::ControlSlot;
use bd_core::tools::{self, Tool};
use bd_core::{JobSnapshot, JobState, ThemeMode};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::app::{App, UiMsg};
use crate::i18n::{t, tf};
use crate::menu::{self, Target};
use crate::{
    platform, settings_view, AccountsState, AppWindow, Columns, DownloadsState, ExtractionState, GrabberState,
    MenuState, SettingsState,
};

type Shared = Rc<RefCell<App>>;
type Action<'a> = &'a dyn Fn(&mut App, &AppWindow);

/// Runs `f` with the app state and the window, if the window still exists.
fn with(ui: &AppWindow, app: &Shared) -> impl Fn(Action) {
    let (weak, app) = (ui.as_weak(), app.clone());
    move |f| {
        if let Some(ui) = weak.upgrade() {
            f(&mut app.borrow_mut(), &ui);
        }
    }
}

pub fn init_ui(ui: &AppWindow, app: &Shared) {
    let app = app.borrow();
    let s = ui.global::<SettingsState>();
    s.set_theme_mode(match app.settings.theme {
        ThemeMode::System => 0,
        ThemeMode::Light => 1,
        ThemeMode::Dark => 2,
    });
    ui.set_compact(app.settings.text("density", "comfortable") == "compact");
    ui.global::<DownloadsState>().set_columns(columns_from(app.settings.text("columns", DEFAULT_COLUMNS)));
    let e = ui.global::<ExtractionState>();
    e.set_passwords(app.settings.archive_passwords.join("\n").into());
    e.set_auto(app.modules.is_enabled("extraction"));
    e.set_delete_after(app.settings.delete_archives);
    e.set_try_passwords(app.settings.flag("try-passwords", true));
    ui.global::<DownloadsState>().set_parallel(app.settings.max_parallel as i32);
    ui.global::<GrabberState>().set_auto_start(app.settings.auto_start_grabbed);
    ui.global::<GrabberState>().set_folder(app.grab_root().display().to_string().into());
    ui.set_version(env!("CARGO_PKG_VERSION").into());

    let a = ui.global::<AccountsState>();
    a.set_services(ModelRc::new(VecModel::from(
        SERVICES.iter().map(|s| SharedString::from(s.name)).collect::<Vec<_>>(),
    )));
    a.set_service_needs_username(ModelRc::new(VecModel::from(
        SERVICES.iter().map(|s| s.needs_username).collect::<Vec<_>>(),
    )));
    set_service_texts(ui);
    app.refresh_accounts(ui);
    app.refresh_modules(ui);
}

/// Account form texts and the palette shortcut, which depend on the language.
pub fn set_service_texts(ui: &AppWindow) {
    ui.set_palette_keys(crate::commands::keys_label("Ctrl+K").into());
    let a = ui.global::<AccountsState>();
    a.set_service_secret_labels(ModelRc::new(VecModel::from(
        SERVICES.iter().map(|s| SharedString::from(t(s.secret_label))).collect::<Vec<_>>(),
    )));
    // Help is a web address, or a sentence to translate.
    a.set_service_help(ModelRc::new(VecModel::from(
        SERVICES
            .iter()
            .map(|s| SharedString::from(if s.help.contains(' ') { t(s.help) } else { s.help.to_owned() }))
            .collect::<Vec<_>>(),
    )));
}

pub fn wire_all(ui: &AppWindow, app: &Shared) {
    wire_downloads(ui, app);
    wire_add_dialog(ui, app);
    wire_grabber(ui, app);
    wire_accounts(ui, app);
    wire_settings(ui, app);
    wire_extraction(ui, app);
    wire_window(ui, app);
    wire_menu(ui, app);
}

pub const DEFAULT_COLUMNS: &str = "hoster,size,progress,speed,eta,status";

fn columns_from(list: &str) -> Columns {
    let has = |name: &str| list.split(',').any(|c| c.trim() == name);
    Columns {
        hoster: has("hoster"),
        size: has("size"),
        progress: has("progress"),
        speed: has("speed"),
        eta: has("eta"),
        status: has("status"),
        package: has("package"),
        added: has("added"),
        downloaded: has("downloaded"),
        connections: has("connections"),
    }
}

pub fn toggle(app: &App, job: &JobSnapshot) {
    match job.state {
        JobState::Downloading | JobState::Queued => app.manager.pause(job.id),
        JobState::Paused | JobState::Failed(_) => app.manager.resume(job.id),
        JobState::Finished => {}
    }
}

fn wire_downloads(ui: &AppWindow, app: &Shared) {
    let state = ui.global::<DownloadsState>();

    let run = with(ui, app);
    state.on_filter_changed(move || run(&|app, ui| app.refresh(ui)));

    let run = with(ui, app);
    state.on_parallel_changed(move |value| {
        run(&|app, ui| {
            app.settings.max_parallel = value.clamp(1, 50) as usize;
            app.apply_config();
            app.save_settings();
            crate::settings_view::refresh(app, ui);
        })
    });

    let weak = ui.as_weak();
    state.on_add_links(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_add_dialog_open(true);
        }
    });

    let run = with(ui, app);
    state.on_start_all(move || {
        run(&|app, _| {
            app.manager.resume_all();
            app.toast(t("Queue started"));
        })
    });

    let run = with(ui, app);
    state.on_pause_all(move || {
        run(&|app, _| {
            app.manager.pause_all();
            app.toast(t("All downloads paused"));
        })
    });

    let run = with(ui, app);
    state.on_select(move |row| {
        run(&|app, ui| {
            app.selected = app.job_at(row).map(|j| j.id);
            app.refresh(ui);
        })
    });

    let run = with(ui, app);
    state.on_activate(move |row| {
        run(&|app, _| {
            if let Some(job) = app.job_at(row).cloned() {
                match (&job.state, &job.path) {
                    (JobState::Finished, Some(path)) => platform::open(path),
                    _ => toggle(app, &job),
                }
            }
        })
    });

    let run = with(ui, app);
    state.on_pause_resume(move |row| {
        run(&|app, _| {
            if let Some(job) = app.job_at(row).cloned() {
                toggle(app, &job);
            }
        })
    });

    let run = with(ui, app);
    state.on_row_action(move |row, action| {
        run(&|app, ui| {
            if let Some(job) = app.job_at(row).cloned() {
                job_action(app, ui, &job, &action);
            }
        })
    });

    let run = with(ui, app);
    state.on_clear_finished(move || {
        run(&|app, ui| {
            app.manager.clear_finished();
            app.refresh(ui);
        })
    });

    let run = with(ui, app);
    state.on_toggle_column(move |name| {
        run(&|app, ui| {
            let mut list: Vec<String> = app
                .settings
                .text("columns", DEFAULT_COLUMNS)
                .split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            if name == "reset" {
                list = DEFAULT_COLUMNS.split(',').map(str::to_owned).collect();
            } else if let Some(pos) = list.iter().position(|c| *c == *name) {
                list.remove(pos);
            } else {
                list.push(name.to_string());
            }
            let joined = list.join(",");
            ui.global::<DownloadsState>().set_columns(columns_from(&joined));
            app.settings.set_option("columns", joined);
            app.save_settings();
        })
    });
}

fn wire_add_dialog(ui: &AppWindow, app: &Shared) {
    let weak = ui.as_weak();
    ui.on_add_dialog_edited(move |text| {
        if let Some(ui) = weak.upgrade() {
            ui.set_add_dialog_detected(extract_links(&text).len() as i32);
        }
    });

    let run = with(ui, app);
    ui.on_add_dialog_confirm(move |text| {
        run(&|app, ui| {
            let links = extract_links(&text);
            if links.is_empty() {
                app.toast_error(t("No link found in the text"));
                return;
            }
            let count = app.add_links(links, "Paste", false);
            app.toast(format!("{} {count}", t("Links added:")));
            ui.set_add_dialog_open(false);
            ui.set_add_dialog_text(SharedString::new());
            ui.set_add_dialog_detected(0);
            ui.set_page(if app.settings.auto_start_grabbed { 0 } else { 1 });
            app.refresh_grabber(ui, true);
        })
    });
}

fn wire_grabber(ui: &AppWindow, app: &Shared) {
    let g = ui.global::<GrabberState>();

    let weak = ui.as_weak();
    g.on_add_links(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_add_dialog_open(true);
        }
    });

    let run = with(ui, app);
    g.on_start_selected(move || {
        run(&|app, ui| {
            let root = app.grab_root();
            let visible = |link: &bd_core::grabber::GrabbedLink| app.grab_visible(link);
            let specs = app.grabber.take_selected(&root, crate::schema::subfolder_rule(&app.settings), &visible);
            let count = specs.len();
            for spec in specs {
                app.manager.add_spec(spec);
            }
            if count > 0 {
                app.remember_folder(&root);
                app.save_settings();
                app.toast(format!("▶ {count}"));
                ui.set_page(0);
            }
            app.refresh_grabber(ui, true);
        })
    });

    let run = with(ui, app);
    g.on_select_all(move |on| {
        run(&|app, ui| {
            // Only the links the filters show.
            for link in app.grabber.snapshot().iter().filter(|l| app.grab_visible(l)) {
                app.grabber.set_selected(link.id, on);
            }
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_remove_offline(move || {
        run(&|app, ui| {
            app.grabber.remove_offline();
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_recheck_visible(move || {
        run(&|app, ui| {
            let ids: Vec<u64> = app
                .grabber
                .snapshot()
                .iter()
                .filter(|l| app.grab_visible(l))
                .filter(|l| !matches!(l.status, LinkStatus::Online | LinkStatus::Checking))
                .map(|l| l.id)
                .collect();
            let started = app.grabber.recheck(&ids);
            app.toast(tf("Checking {} links again", &[&started]));
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_clear(move || {
        run(&|app, ui| {
            app.grabber.clear();
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_toggle_package(move |package| {
        run(&|app, ui| {
            let package = package.to_string();
            if !app.closed_packages.remove(&package) {
                app.closed_packages.insert(package);
            }
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_toggle_torrent_files(move |id| {
        run(&|app, ui| {
            let id = id as u64;
            if !app.toggled_torrents.remove(&id) {
                app.toggled_torrents.insert(id);
            }
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_check_package(move |package, on| {
        run(&|app, ui| {
            for link in app.grabber.snapshot().iter().filter(|l| l.package == *package && app.grab_visible(l)) {
                app.grabber.set_selected(link.id, on);
            }
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_check_link(move |id, on| {
        run(&|app, ui| {
            app.grabber.set_selected(id as u64, on);
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_choose_format(move |id, index| {
        run(&|app, ui| {
            app.grabber.set_video_choice(id as u64, index.max(0) as usize);
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_package_password(move |package, password| {
        run(&|app, _| app.grabber.set_package_password(&package, &password))
    });
    let run = with(ui, app);
    g.on_package_folder(move |package| run(&|app, ui| choose_package_folder(app, ui, &package)));
    let run = with(ui, app);
    g.on_package_subfolder(move |package, on| {
        run(&|app, ui| {
            app.grabber.set_package_subfolder(&package, on);
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_rename_package(move |old, new| run(&|app, ui| rename_package(app, ui, &old, &new)));

    // Filters.
    let run = with(ui, app);
    g.on_toggle_host(move |host| {
        run(&|app, ui| {
            let host = host.to_string();
            if !app.hidden_hosts.remove(&host) {
                app.hidden_hosts.insert(host);
            }
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_only_host(move |host| {
        run(&|app, ui| {
            app.hidden_hosts = app.grabber.snapshot().iter().map(|l| l.host()).filter(|h| *h != *host).collect();
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_all_hosts(move |on| {
        run(&|app, ui| {
            app.hidden_hosts =
                if on { Default::default() } else { app.grabber.snapshot().iter().map(|l| l.host()).collect() };
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_toggle_status(move |kind| {
        run(&|app, ui| {
            if !app.hidden_statuses.remove(&kind) {
                app.hidden_statuses.insert(kind);
            }
            app.refresh_grabber(ui, true);
        })
    });
    let run = with(ui, app);
    g.on_show_all(move || {
        run(&|app, ui| {
            app.hidden_hosts.clear();
            app.hidden_statuses.clear();
            app.refresh_grabber(ui, true);
        })
    });

    // Save folder.
    let run = with(ui, app);
    g.on_folder_edited(move |text| {
        run(&|app, _| {
            let text = text.trim();
            app.grab_folder = (!text.is_empty()).then(|| PathBuf::from(text));
        })
    });
    let run = with(ui, app);
    g.on_browse_folder(move || {
        run(&|app, ui| {
            if let Some(folder) = rfd::FileDialog::new().set_directory(app.grab_root()).pick_folder() {
                set_grab_folder(app, ui, folder);
            }
        })
    });

    let run = with(ui, app);
    g.on_open_menu(move |row, x, y| {
        run(&|app, ui| {
            if row == -2 {
                let items = menu::recent_items(ui, &app.recent_folders());
                menu::show(app, ui, Target::RecentFolders, items, x, y);
                return;
            }
            let Some(target) = usize::try_from(row).ok().and_then(|i| app.grab_targets.get(i)).cloned() else {
                return;
            };
            let items = match &target {
                Target::GrabLink(id) => {
                    let Some(link) = app.grabber.snapshot().into_iter().find(|l| l.id == *id) else { return };
                    menu::grab_link_items(ui, &link)
                }
                Target::GrabPackage(package) => menu::grab_package_items(
                    ui,
                    !app.closed_packages.contains(package),
                    app.grabber.package_folder(package).is_some(),
                    app.grabber.package_subfolder(package, crate::schema::subfolder_rule(&app.settings)),
                ),
                _ => return,
            };
            menu::show(app, ui, target, items, x, y);
        })
    });

    let run = with(ui, app);
    g.on_clipboard_toggled(move |on| run(&|app, ui| set_module(app, ui, "clipboard", on)));
    let run = with(ui, app);
    g.on_clicknload_toggled(move |on| run(&|app, ui| set_module(app, ui, "click-n-load", on)));
    let run = with(ui, app);
    g.on_auto_start_toggled(move |on| {
        run(&|app, _| {
            app.settings.auto_start_grabbed = on;
            app.save_settings();
        })
    });
}

fn set_grab_folder(app: &mut App, ui: &AppWindow, folder: PathBuf) {
    ui.global::<GrabberState>().set_folder(folder.display().to_string().into());
    app.grab_folder = Some(folder);
    app.refresh_grabber(ui, true);
}

fn rename_package(app: &mut App, ui: &AppWindow, old: &str, new: &str) {
    ui.global::<GrabberState>().set_renaming(SharedString::new());
    let new = new.trim();
    if !new.is_empty() && new != old {
        app.grabber.rename_package(old, new);
        if app.closed_packages.remove(old) {
            app.closed_packages.insert(new.to_owned());
        }
    }
    app.refresh_grabber(ui, true);
}

fn choose_package_folder(app: &mut App, ui: &AppWindow, package: &str) {
    let start = app.grabber.package_folder(package).unwrap_or_else(|| app.grab_root());
    if let Some(folder) = rfd::FileDialog::new().set_directory(start).pick_folder() {
        app.grabber.set_package_folder(package, Some(folder));
        app.refresh_grabber(ui, true);
    }
}

/// Runs the entry picked in a context menu.
fn menu_activated(app: &mut App, ui: &AppWindow, id: &str) {
    let target = app.menu.target.clone();
    menu::close(app, ui);
    match target {
        Some(Target::Job(job_id)) => {
            if let Some(job) = app.jobs.iter().find(|j| j.id == job_id).cloned() {
                job_action(app, ui, &job, id);
            }
        }
        Some(Target::Columns) => ui.global::<DownloadsState>().invoke_toggle_column(id.into()),
        Some(Target::GrabLink(link_id)) => {
            match id {
                "recheck" => {
                    app.grabber.recheck(&[link_id]);
                }
                "mirror" => app.grabber.use_mirror(link_id, 0),
                "copy-link" => {
                    if let Some(link) = app.grabber.snapshot().into_iter().find(|l| l.id == link_id) {
                        app.ignore_clipboard = Some(link.url.to_string());
                        if platform::copy_text(link.url.as_str()) {
                            app.toast(t("Link copied"));
                        }
                    }
                }
                "remove" => app.grabber.remove(&[link_id]),
                _ => {}
            }
            app.refresh_grabber(ui, true);
        }
        Some(Target::GrabPackage(package)) => {
            match id {
                "folder" => choose_package_folder(app, ui, &package),
                "folder-default" => app.grabber.set_package_folder(&package, None),
                "subfolder" => {
                    let on = app.grabber.package_subfolder(&package, crate::schema::subfolder_rule(&app.settings));
                    app.grabber.set_package_subfolder(&package, !on);
                }
                "rename" => ui.global::<GrabberState>().set_renaming(package.as_str().into()),
                "recheck" => {
                    let ids: Vec<u64> =
                        app.grabber.snapshot().iter().filter(|l| l.package == package).map(|l| l.id).collect();
                    app.grabber.recheck(&ids);
                }
                "toggle" => {
                    if !app.closed_packages.remove(&package) {
                        app.closed_packages.insert(package.clone());
                    }
                }
                "remove" => app.grabber.remove_package(&package),
                _ => {}
            }
            app.refresh_grabber(ui, true);
        }
        Some(Target::RecentFolders) => {
            if id == "recent-clear" {
                app.settings.set_option("recent-folders", "");
                app.save_settings();
                app.refresh_grabber(ui, true);
            } else if let Some(i) = id.strip_prefix("recent:").and_then(|i| i.parse::<usize>().ok()) {
                if let Some(folder) = app.recent_folders().get(i).cloned() {
                    set_grab_folder(app, ui, folder);
                }
            }
        }
        None => {}
    }
}

fn wire_menu(ui: &AppWindow, app: &Shared) {
    let m = ui.global::<MenuState>();
    let run = with(ui, app);
    m.on_activated(move |id| run(&|app, ui| menu_activated(app, ui, &id)));
    let run = with(ui, app);
    m.on_open_sub(move |index| run(&|app, ui| menu::open_sub(app, ui, index)));
    let run = with(ui, app);
    m.on_key(move |key| {
        run(&|app, ui| {
            if let Some(id) = menu::key(app, ui, &key) {
                menu_activated(app, ui, &id);
            }
        })
    });
    let run = with(ui, app);
    m.on_closed(move || run(&|app, ui| menu::close(app, ui)));

    let run = with(ui, app);
    ui.global::<DownloadsState>().on_open_menu(move |row, x, y| {
        run(&|app, ui| {
            if row < 0 {
                let items = menu::column_items(ui);
                menu::show(app, ui, Target::Columns, items, x, y);
            } else if let Some(job) = app.job_at(row).cloned() {
                app.selected = Some(job.id);
                let items = menu::job_items(ui, &job);
                menu::show(app, ui, Target::Job(job.id), items, x, y);
                app.refresh(ui);
            }
        })
    });
}
pub fn set_module(app: &mut App, ui: &AppWindow, id: &str, on: bool) {
    match app.modules.set_enabled(id, on) {
        Ok(changed) if !changed.is_empty() => {
            let names: Vec<String> = changed.iter().filter_map(|c| app.modules.get(c)).map(|m| t(m.name)).collect();
            app.toast(format!("{} {}", if on { "+" } else { "−" }, names.join(", ")));
        }
        Ok(_) => {}
        Err(e) => app.toast_error(e.to_string()),
    }
    app.apply_config();
    app.sync_clicknload();
    app.sync_bridge();
    app.save_settings();
    app.refresh_modules(ui);
}

fn check_account(app: &App, service: String, username: String, secret: String, save: bool) {
    let resolver = app.resolver.clone();
    let sender = app.sender.clone();
    app.runtime.spawn(async move {
        let result = resolver.check_account(&service, &username, &secret).await;
        let _ = sender.send(UiMsg::AccountChecked { service, username, result, save_secret: save.then_some(secret) });
    });
}

fn wire_accounts(ui: &AppWindow, app: &Shared) {
    let a = ui.global::<AccountsState>();

    let run = with(ui, app);
    a.on_add_account(move || {
        run(&|app, ui| {
            let state = ui.global::<AccountsState>();
            let Some(service) = SERVICES.get(state.get_form_service().max(0) as usize) else { return };
            let secret = state.get_form_secret().trim().to_owned();
            let username = if service.needs_username {
                state.get_form_username().trim().to_owned()
            } else {
                service.name.to_owned()
            };
            if secret.is_empty() || username.is_empty() {
                state.set_form_error(true);
                state.set_form_message(format!("{} ?", t(service.secret_label)).into());
                return;
            }
            state.set_form_busy(true);
            state.set_form_message(SharedString::new());
            check_account(app, service.id.to_owned(), username, secret, true);
        })
    });

    let run = with(ui, app);
    a.on_check(move |service, username| {
        run(&|app, _| {
            let account =
                app.accounts.list().iter().find(|a| a.service == *service && a.username == *username).cloned();
            if let Some(secret) = account.as_ref().and_then(|a| app.accounts.secret(a)) {
                check_account(app, service.to_string(), username.to_string(), secret, false);
            }
        })
    });

    let run = with(ui, app);
    a.on_remove(move |service, username| {
        run(&|app, ui| {
            if let Err(e) = app.accounts.remove(&service, &username) {
                app.toast_error(e);
            }
            app.apply_config();
            app.refresh_accounts(ui);
        })
    });

    let run = with(ui, app);
    a.on_set_enabled(move |service, username, on| {
        run(&|app, ui| {
            let _ = app.accounts.set_enabled(&service, &username, on);
            app.apply_config();
            app.refresh_accounts(ui);
        })
    });
    let _ = Account { service: String::new(), username: String::new(), enabled: true };
}

fn wire_settings(ui: &AppWindow, app: &Shared) {
    let s = ui.global::<SettingsState>();

    let run = with(ui, app);
    s.on_category_selected(move |_| run(&|app, ui| settings_view::refresh(app, ui)));
    let run = with(ui, app);
    s.on_search_changed(move || run(&|app, ui| settings_view::refresh(app, ui)));
    let run = with(ui, app);
    s.on_show_advanced_changed(move |_| run(&|app, ui| settings_view::refresh(app, ui)));
    let run = with(ui, app);
    s.on_item_changed(move |id, value| run(&|app, ui| settings_view::changed(app, ui, &id, &value)));
    let run = with(ui, app);
    s.on_browse(move |id| run(&|app, ui| settings_view::browse(app, ui, &id)));
    let run = with(ui, app);
    s.on_reset_page(move || run(&|app, ui| settings_view::reset_page(app, ui)));
    let run = with(ui, app);
    s.on_copy_json(move || run(&|app, _| settings_view::copy_json(app)));

    let run = with(ui, app);
    s.on_theme_changed(move |mode| {
        run(&|app, ui| {
            app.settings.theme = match mode {
                1 => ThemeMode::Light,
                2 => ThemeMode::Dark,
                _ => ThemeMode::System,
            };
            app.save_settings();
            ui.invoke_apply_theme(mode);
            settings_view::refresh(app, ui);
        })
    });

    let run = with(ui, app);
    s.on_install_tool(move |name| {
        run(&|app, ui| {
            if app.tool_slot.is_some() {
                return;
            }
            let tool = if name == "ffmpeg" { Tool::Ffmpeg } else { Tool::YtDlp };
            let slot = Arc::new(ControlSlot::default());
            app.tool_slot = Some((tool, slot.clone()));
            let engine = app.manager.engine().clone();
            let sender = app.sender.clone();
            app.runtime.spawn(async move {
                let result = tools::install(tool, &engine, slot).await;
                let _ = sender.send(UiMsg::ToolInstalled { tool, result });
            });
            if !app.modules.is_enabled("video") {
                set_module(app, ui, "video", true);
            }
            app.refresh_tool_status(ui);
        })
    });
}

fn wire_extraction(ui: &AppWindow, app: &Shared) {
    let e = ui.global::<ExtractionState>();

    let run = with(ui, app);
    e.on_passwords_changed(move |text| {
        run(&|app, _| {
            app.settings.archive_passwords =
                text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect();
            app.save_settings();
        })
    });

    let run = with(ui, app);
    e.on_flag_changed(move |flag, on| {
        run(&|app, ui| {
            match flag.as_str() {
                "auto" => set_module(app, ui, "extraction", on),
                "delete" => app.settings.delete_archives = on,
                "passwords" => app.settings.set_option("try-passwords", on),
                _ => {}
            }
            app.save_settings();
        })
    });

    let run = with(ui, app);
    e.on_clear_finished(move || {
        run(&|app, ui| {
            app.extract_jobs.retain(|j| j.outcome.is_none());
            app.refresh_extraction(ui, true);
        })
    });

    let run = with(ui, app);
    e.on_open_folder(move |row| {
        run(&|app, _| {
            // Rows are shown newest first.
            let index = app.extract_jobs.len().checked_sub(1 + row.max(0) as usize);
            if let Some(job) = index.and_then(|i| app.extract_jobs.get(i)) {
                platform::reveal(&job.dir);
            }
        })
    });
}

/// Frameless window: drag, resize, minimize, maximize, close, speed box.
fn wire_window(ui: &AppWindow, app: &Shared) {
    let run = with(ui, app);
    ui.on_open_help(move || run(&|app, _| app.toast(t("Documentation coming soon"))));
    let run = with(ui, app);
    ui.on_open_mini(move || run(&|app, ui| crate::mini::open(app, ui)));
    let run = with(ui, app);
    ui.on_update_download(move || run(&|app, ui| crate::update::download(app, ui)));
    let run = with(ui, app);
    ui.on_update_skip(move || run(&|app, ui| crate::update::skip(app, ui)));
    let run = with(ui, app);
    ui.on_ip_refresh(move || run(&|app, ui| crate::publicip::refresh_now(app, ui)));

    let run = with(ui, app);
    ui.on_palette_search(move |query| run(&|app, ui| crate::commands::fill_palette(app, ui, &query)));
    let run = with(ui, app);
    ui.on_command(move |id| run(&|app, ui| crate::commands::run(app, ui, &id)));

    let s = ui.global::<SettingsState>();
    let run = with(ui, app);
    s.on_rule_add(move || {
        run(&|app, ui| {
            crate::scheduler::add(&mut app.settings);
            app.save_settings();
            settings_view::refresh(app, ui);
        })
    });
    let run = with(ui, app);
    s.on_rule_remove(move |index| {
        run(&|app, ui| {
            crate::scheduler::remove(&mut app.settings, index.max(0) as usize);
            app.save_settings();
            settings_view::refresh(app, ui);
        })
    });
    let run = with(ui, app);
    s.on_rule_changed(move |index, field, value| {
        run(&|app, ui| {
            crate::scheduler::change(&mut app.settings, index.max(0) as usize, &field, &value);
            app.save_settings();
            // Text fields would lose focus on every key: only rebuild for choices.
            if field != "from" && field != "to" && field != "value" {
                settings_view::refresh(app, ui);
            }
        })
    });

    let weak = ui.as_weak();
    ui.on_window_drag(move || {
        if let Some(ui) = weak.upgrade() {
            crate::frame::drag(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.on_window_resize(move |direction| {
        if let Some(ui) = weak.upgrade() {
            crate::frame::resize(&ui, direction);
        }
    });
    let weak = ui.as_weak();
    ui.on_window_minimize(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_minimized(true);
        }
    });
    let weak = ui.as_weak();
    ui.on_window_toggle_maximize(move || {
        if let Some(ui) = weak.upgrade() {
            let maximized = !ui.window().is_maximized();
            ui.window().set_maximized(maximized);
            ui.set_is_max(maximized);
        }
    });
    let run = with(ui, app);
    ui.on_window_close(move || {
        run(&|app, ui| {
            if app.tray.is_some() && app.settings.close_to_tray && !app.quitting {
                let _ = ui.hide();
            } else {
                let _ = slint::quit_event_loop();
            }
        })
    });

    let run = with(ui, app);
    ui.on_apply_speed_limit(move |text, unit| {
        run(&|app, ui| {
            let value: f64 = text.trim().replace(',', ".").parse().unwrap_or(0.0);
            let kib = if unit == 1 { value * 1024.0 } else { value };
            app.settings.speed_limit_kib = kib.max(0.0).round() as u64;
            if app.settings.speed_limit_kib > 0 && !app.modules.is_enabled("speed-limit") {
                let _ = app.modules.set_enabled("speed-limit", true);
            }
            app.apply_config();
            app.save_settings();
            settings_view::refresh(app, ui);
        })
    });
    let run = with(ui, app);
    ui.on_clear_speed_limit(move || {
        run(&|app, ui| {
            app.settings.speed_limit_kib = 0;
            ui.set_speed_input(SharedString::new());
            app.apply_config();
            app.save_settings();
            settings_view::refresh(app, ui);
        })
    });
    let run = with(ui, app);
    ui.on_pause_all(move || run(&|app, _| app.manager.pause_all()));
    let run = with(ui, app);
    ui.on_resume_all(move || run(&|app, _| app.manager.resume_all()));

    let run = with(ui, app);
    ui.on_captcha_answer(move |value| {
        run(&|app, ui| crate::captcha::answer(app, ui, Some(value.to_string())));
    });
    let run = with(ui, app);
    ui.on_captcha_skip(move || run(&|app, ui| crate::captcha::answer(app, ui, None)));
    let run = with(ui, app);
    ui.on_captcha_open_page(move || run(&|app, _| crate::captcha::open_page(app)));

    let run = with(ui, app);
    ui.on_input_confirm(move |value| {
        run(&|app, ui| {
            let Some((id, action)) = app.input_action.take() else { return };
            match action.as_str() {
                "rename" => {
                    if let Err(e) = app.manager.rename(id, &value) {
                        app.toast_error(e);
                    }
                }
                "file-limit" => {
                    let mb: f64 = value.trim().replace(',', ".").parse().unwrap_or(0.0);
                    app.manager.set_job_limit(id, (mb * 1_048_576.0).max(0.0) as u64);
                }
                _ => {}
            }
            app.refresh(ui);
        })
    });
}

/// Runs an action from the menu or the row buttons on a download.
pub fn job_action(app: &mut App, ui: &AppWindow, job: &JobSnapshot, action: &str) {
    match action {
        "open-file" => {
            if let Some(path) = &job.path {
                platform::open(path);
            }
        }
        "open-folder" => {
            // The finished file, else the partial file (a torrent writes
            // under its own name), else the folder.
            let part = job.dest_dir.join(format!("{}.part", job.name));
            let named = job.dest_dir.join(&job.name);
            let target = job
                .path
                .clone()
                .filter(|p| p.exists())
                .or_else(|| part.exists().then_some(part))
                .or_else(|| (!job.name.is_empty() && named.exists()).then_some(named))
                .unwrap_or_else(|| job.dest_dir.clone());
            platform::reveal(&target);
        }
        "copy-link" => {
            app.ignore_clipboard = Some(job.url.to_string());
            if platform::copy_text(job.url.as_str()) {
                app.toast(t("Link copied"));
            }
        }
        "copy-name" => {
            app.ignore_clipboard = Some(job.name.clone());
            platform::copy_text(&job.name);
        }
        "copy-path" => {
            let path = job.path.clone().unwrap_or_else(|| job.dest_dir.join(&job.name)).display().to_string();
            app.ignore_clipboard = Some(path.clone());
            platform::copy_text(&path);
        }
        "remove" | "delete" => {
            app.manager.remove(job.id, action == "delete");
            if app.selected == Some(job.id) {
                app.selected = None;
            }
            app.toast(format!("− {}", job.name));
        }
        "clear-finished" => app.manager.clear_finished(),
        "start" => app.manager.resume(job.id),
        "force-start" => app.manager.force_start(job.id),
        "pause" => app.manager.pause(job.id),
        "reset" => app.manager.reset(job.id, false),
        "restart" => app.manager.reset(job.id, true),
        "extract" => {
            if let Some(path) = job.path.clone() {
                let package = job.spec.package.clone().unwrap_or_else(|| job.name.clone());
                let files: Vec<PathBuf> = app
                    .jobs
                    .iter()
                    .filter(|j| j.spec.package.is_some() && j.spec.package == job.spec.package)
                    .filter_map(|j| j.path.clone())
                    .chain(std::iter::once(path))
                    .collect();
                app.start_extraction(package, job.dest_dir.clone(), files, job.spec.password.clone());
                ui.set_page(3);
            }
        }
        "rename" => {
            app.input_action = Some((job.id, "rename".to_owned()));
            ui.set_input_title(t("Rename").into());
            ui.set_input_hint(job.name.as_str().into());
            ui.set_input_value(job.name.as_str().into());
            ui.set_input_open(true);
        }
        "file-limit" => {
            app.input_action = Some((job.id, "file-limit".to_owned()));
            ui.set_input_title(t("Speed limit for this file").into());
            ui.set_input_hint(t("In MB/s, any value. 0 removes the limit.").into());
            let current = job.spec.rate_limit as f64 / 1_048_576.0;
            ui.set_input_value(if current > 0.0 { format!("{current:.2}") } else { String::new() }.into());
            ui.set_input_open(true);
        }
        "file-limit:0" => app.manager.set_job_limit(job.id, 0),
        "change-folder" => {
            if let Some(dir) = rfd::FileDialog::new().set_directory(&job.dest_dir).pick_folder() {
                if let Err(e) = app.manager.change_folder(job.id, &dir) {
                    app.toast_error(e);
                }
            }
        }
        "properties" => {
            app.selected = Some(job.id);
        }
        other => {
            if let Some(p) = other.strip_prefix("priority:") {
                app.manager.set_priority(job.id, p.parse().unwrap_or(0));
            } else if let Some(n) = other.strip_prefix("connections:") {
                app.manager.set_job_connections(job.id, n.parse().unwrap_or(8));
                app.toast(t("Applies at the next start"));
            } else if let Some(to) = other.strip_prefix("move:") {
                let to = match to {
                    "top" => bd_core::manager::Move::Top,
                    "up" => bd_core::manager::Move::Up,
                    "down" => bd_core::manager::Move::Down,
                    _ => bd_core::manager::Move::Bottom,
                };
                app.manager.move_job(job.id, to);
            } else {
                tracing::debug!(action = other, "unknown row action");
            }
        }
    }
    app.refresh(ui);
}
