use std::{cell::Cell, rc::Rc};

use adw::prelude::*;
use gtk::{gio, glib};
use openremote_proto::ui;

use crate::{generated::tokens::space, link::Link, problem::px, words::Words};

pub(crate) struct Tools {
    words: Words,
    link: Link,
    session: u64,
    pub(crate) display: gtk::MenuButton,
    display_number: gtk::Label,
    display_menu: gio::Menu,
    pub(crate) keyboard: gtk::MenuButton,
    pub(crate) view_only: gtk::Image,
    full_keyboard: gtk::Switch,
    swap: gtk::CheckButton,
    caps_lock: gtk::CheckButton,
    ctrl_alt_del: gtk::Button,
    pub(crate) files: gtk::MenuButton,
    files_badge: gtk::Label,
    files_list: gtk::Box,
    pub(crate) connection: gtk::MenuButton,
    connection_grid: gtk::Grid,
    updating: Rc<Cell<bool>>,
    machine: Rc<std::cell::RefCell<String>>,
}

impl Tools {
    pub(crate) fn new(words: Words, link: &Link, session: u64, window: &adw::ApplicationWindow) -> Self {
        let display_menu = gio::Menu::new();
        let display_number = gtk::Label::new(None);
        let display_face = gtk::Box::new(gtk::Orientation::Horizontal, px(space::XS));
        display_face.append(&gtk::Image::from_icon_name("video-display-symbolic"));
        display_face.append(&display_number);
        let display = gtk::MenuButton::new();
        display.set_child(Some(&display_face));
        display.set_menu_model(Some(&display_menu));
        let actions = gio::SimpleActionGroup::new();
        let switch_display = gio::SimpleAction::new("display", Some(glib::VariantTy::UINT32));
        let sender = link.clone();
        switch_display.connect_activate(move |_, parameter| {
            if let Some(display) = parameter.and_then(glib::Variant::get::<u32>) {
                sender.send(ui::intent::Intent::SwitchDisplay(ui::SwitchDisplay {
                    session,
                    display,
                }));
            }
        });
        actions.add_action(&switch_display);
        window.insert_action_group("session", Some(&actions));
        let updating = Rc::new(Cell::new(false));
        let machine = Rc::new(std::cell::RefCell::new(String::new()));
        let full_keyboard = gtk::Switch::new();
        full_keyboard.set_valign(gtk::Align::Center);
        let swap = gtk::CheckButton::with_label(&words.get("keyboard.swap_command_control"));
        let caps_lock = gtk::CheckButton::with_label(&words.get("keyboard.caps_lock_switches_input"));
        let ctrl_alt_del = gtk::Button::with_label(&words.get("keyboard.send_ctrl_alt_del"));
        ctrl_alt_del.add_css_class("flat");
        let keyboard_box = gtk::Box::new(gtk::Orientation::Vertical, px(space::S));
        let full_row = gtk::Box::new(gtk::Orientation::Horizontal, px(space::M));
        let full_label = gtk::Label::new(Some(&words.get("session.tools.full_keyboard")));
        full_label.set_hexpand(true);
        full_label.set_xalign(0.0);
        full_row.append(&full_label);
        full_row.append(&full_keyboard);
        keyboard_box.append(&full_row);
        keyboard_box.append(&swap);
        keyboard_box.append(&caps_lock);
        keyboard_box.append(&ctrl_alt_del);
        let keyboard = gtk::MenuButton::new();
        keyboard.set_icon_name("input-keyboard-symbolic");
        keyboard.set_tooltip_text(Some(&words.get("session.tools.keyboard")));
        keyboard.set_popover(Some(&popover(&keyboard_box)));
        let view_only = gtk::Image::from_icon_name("view-reveal-symbolic");
        view_only.set_tooltip_text(Some(&words.get("session.tools.view_only")));
        let files_badge = gtk::Label::new(None);
        files_badge.add_css_class("badge");
        files_badge.set_halign(gtk::Align::End);
        files_badge.set_valign(gtk::Align::Start);
        let files_icon = gtk::Overlay::new();
        files_icon.set_child(Some(&gtk::Image::from_icon_name("folder-documents-symbolic")));
        files_icon.add_overlay(&files_badge);
        let files_list = gtk::Box::new(gtk::Orientation::Vertical, px(space::S));
        let files = gtk::MenuButton::new();
        files.set_child(Some(&files_icon));
        files.set_popover(Some(&popover(&files_list)));
        let connection_grid = gtk::Grid::new();
        connection_grid.set_column_spacing(px(space::M).unsigned_abs());
        connection_grid.set_row_spacing(px(space::XS).unsigned_abs());
        let connection = gtk::MenuButton::new();
        connection.set_icon_name("network-cellular-signal-excellent-symbolic");
        connection.set_tooltip_text(Some(&words.get("session.tools.connection")));
        connection.set_popover(Some(&popover(&connection_grid)));
        let tools = Self {
            words,
            link: link.clone(),
            session,
            display,
            display_number,
            display_menu,
            keyboard,
            view_only,
            full_keyboard,
            swap,
            caps_lock,
            ctrl_alt_del,
            files,
            files_badge,
            files_list,
            connection,
            connection_grid,
            updating,
            machine,
        };
        tools.connect();
        tools
    }

    fn connect(&self) {
        let (link, session, updating) = (self.link.clone(), self.session, self.updating.clone());
        self.full_keyboard.connect_active_notify(move |switch| {
            if !updating.get() {
                link.send(ui::intent::Intent::SetFullKeyboard(ui::SessionFlag {
                    session,
                    on: switch.is_active(),
                }));
            }
        });
        for check in [&self.swap, &self.caps_lock] {
            let (link, updating, machine) = (self.link.clone(), self.updating.clone(), self.machine.clone());
            let (swap, caps_lock) = (self.swap.clone(), self.caps_lock.clone());
            check.connect_toggled(move |_| {
                if !updating.get() {
                    link.send(ui::intent::Intent::SetKeyboardPrefs(ui::SetKeyboardPrefs {
                        machine: machine.borrow().clone(),
                        prefs: Some(ui::KeyboardPrefs {
                            swap_command_control: swap.is_active(),
                            caps_lock_switches_input: caps_lock.is_active(),
                        }),
                    }));
                }
            });
        }
        let (link, session) = (self.link.clone(), self.session);
        self.ctrl_alt_del
            .connect_clicked(move |_| link.send(ui::intent::Intent::SendCtrlAltDel(session)));
    }

    pub(crate) fn update(&self, session: &ui::SessionView, window: &adw::ApplicationWindow) {
        let tools = session.tools.clone().unwrap_or_default();
        self.updating.set(true);
        self.machine.replace(session.machine.clone());
        self.view_only.set_visible(tools.view_only);
        self.keyboard.set_visible(tools.keyboard);
        self.full_keyboard.set_active(session.full_keyboard);
        let prefs = session.keyboard.unwrap_or_default();
        self.swap.set_active(prefs.swap_command_control);
        self.caps_lock.set_active(prefs.caps_lock_switches_input);
        self.ctrl_alt_del.set_visible(session.ctrl_alt_del);
        self.updating.set(false);
        self.update_displays(session, &tools);
        self.update_files(session, &tools, window);
        self.update_connection(session);
    }

    fn update_displays(&self, session: &ui::SessionView, tools: &ui::SessionToolbar) {
        self.display.set_tooltip_text(Some(&tools.display));
        self.display_number.set_visible(tools.display_number > 0);
        self.display_number.set_label(&tools.display_number.to_string());
        self.display.set_visible(!tools.display.is_empty());
        self.display_menu.remove_all();
        for display in &session.displays {
            let item = gio::MenuItem::new(Some(&display.name), None);
            item.set_action_and_target_value(Some("session.display"), Some(&display.id.to_variant()));
            self.display_menu.append_item(&item);
        }
    }

    fn update_files(
        &self,
        session: &ui::SessionView,
        tools: &ui::SessionToolbar,
        window: &adw::ApplicationWindow,
    ) {
        self.files.set_visible(!tools.files.is_empty());
        self.files_badge.set_visible(tools.files_badge > 0);
        self.files_badge.set_label(&tools.files_badge.to_string());
        self.files.set_tooltip_text(Some(&tools.files));
        clear(&self.files_list);
        if !session.incoming.is_empty() {
            let header = gtk::Label::new(Some(&self.words.get("session.files.header")));
            header.add_css_class("heading");
            header.set_xalign(0.0);
            self.files_list.append(&header);
            for file in &session.incoming {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, px(space::M));
                let name = gtk::Label::new(Some(&file.name));
                name.set_hexpand(true);
                name.set_xalign(0.0);
                let size = gtk::Label::new(Some(&file.size));
                size.add_css_class("dim-label");
                row.append(&name);
                row.append(&size);
                self.files_list.append(&row);
            }
            let receive = gtk::Button::with_label(&self.words.get("session.files.receive_all"));
            receive.add_css_class("suggested-action");
            let (link, id, parent) = (self.link.clone(), self.session, window.clone());
            receive.connect_clicked(move |_| receive_all(&link, id, &parent));
            self.files_list.append(&receive);
            self.files_list
                .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        self.transfers(session);
        let send = gtk::Button::with_label(&self.words.get("session.files.send"));
        send.add_css_class("flat");
        let (link, id, parent) = (self.link.clone(), self.session, window.clone());
        send.connect_clicked(move |_| send_files(&link, id, &parent));
        self.files_list.append(&send);
    }

    #[allow(clippy::cast_precision_loss)]
    fn transfers(&self, session: &ui::SessionView) {
        if let Some(progress) = &session.files_progress {
            let label = gtk::Label::new(Some(&progress.title));
            label.set_xalign(0.0);
            let bar = gtk::ProgressBar::new();
            bar.set_fraction(progress.done_bytes as f64 / progress.total_bytes.max(1) as f64);
            bar.update_property(&[gtk::accessible::Property::Label(&progress.title)]);
            self.files_list.append(&label);
            self.files_list.append(&bar);
        }
        for transfer in &session.transfers {
            if !transfer.title.is_empty() {
                let label = gtk::Label::new(Some(&transfer.title));
                label.add_css_class("error");
                label.set_xalign(0.0);
                self.files_list.append(&label);
            }
        }
    }

    fn update_connection(&self, session: &ui::SessionView) {
        while let Some(child) = self.connection_grid.first_child() {
            self.connection_grid.remove(&child);
        }
        for (row, stat) in (0..).zip(&session.connection) {
            let name = gtk::Label::new(Some(&stat.label));
            name.add_css_class("dim-label");
            name.set_xalign(1.0);
            name.set_yalign(0.0);
            let value = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let main = gtk::Label::new(Some(&stat.value));
            main.set_xalign(0.0);
            value.append(&main);
            if !stat.detail.is_empty() {
                let detail = gtk::Label::new(Some(&stat.detail));
                detail.add_css_class("dim-label");
                detail.add_css_class("caption");
                detail.set_xalign(0.0);
                value.append(&detail);
            }
            self.connection_grid.attach(&name, 0, row, 1, 1);
            self.connection_grid.attach(&value, 1, row, 1, 1);
        }
    }

    pub(crate) fn warn(&self, warning: bool) {
        if warning {
            self.connection.add_css_class("warning");
        } else {
            self.connection.remove_css_class("warning");
        }
    }
}

fn popover(child: &impl IsA<gtk::Widget>) -> gtk::Popover {
    let popover = gtk::Popover::new();
    child.set_margin_top(px(space::S));
    child.set_margin_bottom(px(space::S));
    child.set_margin_start(px(space::S));
    child.set_margin_end(px(space::S));
    popover.set_child(Some(child));
    popover
}

fn receive_all(link: &Link, session: u64, parent: &adw::ApplicationWindow) {
    let link = link.clone();
    gtk::FileDialog::new().select_folder(Some(parent), gio::Cancellable::NONE, move |chosen| {
        if let Some(folder) = chosen.ok().and_then(|folder| folder.path()) {
            link.send(ui::intent::Intent::ReceiveFiles(ui::ReceiveFiles {
                session,
                folder: folder.to_string_lossy().into_owned(),
            }));
        }
    });
}

fn send_files(link: &Link, session: u64, parent: &adw::ApplicationWindow) {
    let link = link.clone();
    gtk::FileDialog::new().open_multiple(Some(parent), gio::Cancellable::NONE, move |chosen| {
        let Ok(files) = chosen else {
            return;
        };
        let paths: Vec<String> = files
            .iter::<gio::File>()
            .filter_map(Result::ok)
            .filter_map(|file| file.path())
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        if !paths.is_empty() {
            link.send(ui::intent::Intent::SendFiles(ui::SendFiles { session, paths }));
        }
    });
}

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}
