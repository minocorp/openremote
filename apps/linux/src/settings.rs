use std::{cell::RefCell, rc::Rc};

use adw::prelude::*;
use openremote_proto::{ipc, ui};

use crate::{generated::tokens::space, link::Link, problem::px, qr, setup, words::Words};

pub(crate) struct Settings {
    words: Words,
    link: Link,
    dialog: adw::PreferencesDialog,
    page: adw::PreferencesPage,
    groups: RefCell<Vec<adw::PreferencesGroup>>,
}

impl Settings {
    pub(crate) fn new(words: Words, link: &Link) -> Rc<Self> {
        let page = adw::PreferencesPage::new();
        let dialog = adw::PreferencesDialog::new();
        dialog.set_title(&words.get("settings.title"));
        dialog.add(&page);
        Rc::new(Self {
            words,
            link: link.clone(),
            dialog,
            page,
            groups: RefCell::default(),
        })
    }

    pub(crate) fn present(&self, parent: &impl IsA<gtk::Widget>) {
        if self.dialog.parent().is_none() {
            self.dialog.present(Some(parent));
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.dialog.is_mapped()
    }

    pub(crate) fn render(&self, state: &ui::AppState) {
        for group in self.groups.take() {
            self.page.remove(&group);
        }
        let mut groups = Vec::new();
        if let Some(host) = &state.host {
            let hosting = state.hosting.clone().unwrap_or_default();
            if !host.approval_requests.is_empty() {
                groups.push(self.approvals(&host.approval_requests, &hosting.approvals));
            }
            groups.push(self.remote_access(host, &hosting.readiness));
            let steps = state
                .setup
                .as_ref()
                .map_or_default(|setup| setup.steps.as_slice());
            if !steps.is_empty() {
                let group = adw::PreferencesGroup::new();
                for item in steps {
                    group.add(&setup::step_row(self.words, &self.link, item));
                }
                groups.push(group);
            }
            groups.push(self.verification(host));
            if !host.approved_devices.is_empty() || !host.pairing_url.is_empty() {
                groups.push(self.approved(host));
            }
        }
        groups.push(self.viewing(state.settings.unwrap_or_default()));
        groups.push(self.version());
        for group in &groups {
            self.page.add(group);
        }
        self.groups.replace(groups);
    }

    fn approvals(
        &self,
        requests: &[ipc::ApprovalRequest],
        shown: &[ui::HostApproval],
    ) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::new();
        for (request, approval) in requests.iter().zip(shown) {
            let code = approval.code.clone().unwrap_or_default();
            let row = adw::ActionRow::builder()
                .title(&approval.title)
                .subtitle(&code.grouped)
                .build();
            row.upcast_ref::<gtk::Widget>()
                .update_property(&[gtk::accessible::Property::Description(&code.spoken)]);
            for (key, approve) in [("approval.deny", false), ("approval.approve", true)] {
                let button = gtk::Button::with_label(&self.words.get(key));
                button.set_valign(gtk::Align::Center);
                if approve {
                    button.add_css_class("suggested-action");
                }
                let (link, key_sha256) = (self.link.clone(), request.key_sha256.clone());
                button.connect_clicked(move |_| {
                    link.send(ui::intent::Intent::DecideApproval(ui::DecideApproval {
                        key_sha256: key_sha256.clone(),
                        approve,
                    }));
                });
                row.add_suffix(&button);
            }
            group.add(&row);
        }
        group
    }

    fn remote_access(&self, host: &ipc::HostStatus, readiness: &str) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::new();
        let row = adw::SwitchRow::builder()
            .title(self.words.get("settings.allow_remote_access"))
            .active(host.enabled)
            .build();
        if !readiness.is_empty() {
            row.set_subtitle(readiness);
        }
        let link = self.link.clone();
        row.connect_active_notify(move |row| link.send(ui::intent::Intent::SetHostEnabled(row.is_active())));
        group.add(&row);
        group
    }

    fn verification(&self, host: &ipc::HostStatus) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::new();
        let settings = host.settings.unwrap_or_default();
        let biometric = self.switch("settings.require_biometric", settings.require_biometric);
        let lock = self.switch("settings.lock_on_end", settings.lock_on_end);
        for row in [&biometric, &lock] {
            let (link, biometric, lock) = (self.link.clone(), biometric.clone(), lock.clone());
            row.connect_active_notify(move |_| {
                link.send(ui::intent::Intent::SetHostSettings(ipc::HostSettings {
                    require_biometric: biometric.is_active(),
                    lock_on_end: lock.is_active(),
                }));
            });
            group.add(row);
        }
        group
    }

    fn approved(&self, host: &ipc::HostStatus) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::new();
        if !host.pairing_url.is_empty() {
            let add = gtk::Button::from_icon_name("list-add-symbolic");
            add.add_css_class("flat");
            add.set_tooltip_text(Some(&self.words.get("settings.add_device")));
            let (words, url, page) = (self.words, host.pairing_url.clone(), self.page.clone());
            add.connect_clicked(move |_| pairing(words, &url, &page));
            group.set_header_suffix(Some(&add));
        }
        for device in &host.approved_devices {
            let row = adw::ActionRow::builder()
                .title(&device.device_name)
                .subtitle(&device.user_name)
                .build();
            let remove = gtk::Button::from_icon_name("list-remove-symbolic");
            remove.add_css_class("flat");
            remove.set_valign(gtk::Align::Center);
            remove.set_tooltip_text(Some(&self.words.get("settings.remove_device")));
            let (link, key) = (self.link.clone(), device.key_sha256.clone());
            remove.connect_clicked(move |_| link.send(ui::intent::Intent::RemoveApprovedDevice(key.clone())));
            row.add_suffix(&remove);
            group.add(&row);
        }
        group
    }

    fn viewing(&self, settings: ui::Settings) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::new();
        let keep = self.switch("settings.save_last_screen", settings.save_last_screen);
        let saver = self.switch("settings.data_saver", settings.data_saver);
        let check_for_updates = settings.check_for_updates;
        for row in [&keep, &saver] {
            let (link, keep, saver) = (self.link.clone(), keep.clone(), saver.clone());
            row.connect_active_notify(move |_| {
                link.send(ui::intent::Intent::SetSettings(ui::Settings {
                    save_last_screen: keep.is_active(),
                    data_saver: saver.is_active(),
                    check_for_updates,
                }));
            });
            group.add(row);
        }
        group
    }

    fn version(&self) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::new();
        let version = adw::ActionRow::builder()
            .title(self.words.get("settings.version"))
            .subtitle(env!("CARGO_PKG_VERSION"))
            .build();
        group.add(&version);
        for (key, intent) in [
            (
                "settings.copy_diagnostics",
                ui::intent::Intent::CopyDiagnostics(()),
            ),
            (
                "settings.licenses",
                ui::intent::Intent::OpenHelp("settings.licenses".to_owned()),
            ),
        ] {
            let row = adw::ActionRow::builder()
                .title(self.words.get(key))
                .activatable(true)
                .build();
            let link = self.link.clone();
            row.connect_activated(move |_| link.send(intent.clone()));
            group.add(&row);
        }
        group
    }

    fn switch(&self, key: &str, active: bool) -> adw::SwitchRow {
        adw::SwitchRow::builder()
            .title(self.words.get(key))
            .active(active)
            .build()
    }
}

fn pairing(words: Words, url: &str, parent: &adw::PreferencesPage) {
    let column = gtk::Box::new(gtk::Orientation::Vertical, px(space::L));
    column.set_margin_top(px(space::XL));
    column.set_margin_bottom(px(space::XL));
    column.set_margin_start(px(space::XL));
    column.set_margin_end(px(space::XL));
    if let Some(code) = qr::picture(url) {
        code.set_halign(gtk::Align::Center);
        column.append(&code);
    }
    let hint = gtk::Label::new(Some(&words.get("settings.pairing_hint")));
    hint.set_wrap(true);
    column.append(&hint);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&column));
    let dialog = adw::Dialog::new();
    dialog.set_title(&words.get("settings.pairing"));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(parent));
}
