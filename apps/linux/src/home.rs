use std::{cell::RefCell, collections::HashMap, rc::Rc};

use adw::prelude::*;
use gtk::{gio, glib};
use openremote_proto::ui;

use crate::{
    card::{self, Chip, Thumbnails},
    generated::tokens::{presence, space},
    link::Link,
    problem::{self, px},
    words::Words,
};

const GRID: &str = "grid";
const EMPTY: &str = "empty";
const PROBLEM: &str = "problem";
const NOTHING: &str = "nothing";
const WIDTH: i32 = 960;
const HEIGHT: i32 = 640;
const MAX_COLUMNS: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pulse {
    value: u64,
    shown_us: i64,
}

#[derive(Debug, Default)]
struct Endings(Vec<ui::Intent>);

impl Endings {
    fn due<'a>(&mut self, machines: &'a [ui::Machine]) -> Vec<(&'a str, &'a ui::CardEnding)> {
        let current: Vec<(&str, &ui::CardEnding)> = machines
            .iter()
            .filter_map(|machine| Some((machine.id.as_str(), machine.ending.as_ref()?)))
            .collect();
        self.0.retain(|shown| {
            current
                .iter()
                .any(|(_, ending)| ending.dismiss.as_ref() == Some(shown))
        });
        current
            .into_iter()
            .filter(|(_, ending)| {
                ending
                    .dismiss
                    .as_ref()
                    .is_none_or(|dismiss| !self.0.contains(dismiss))
            })
            .collect()
    }

    fn shown(&mut self, ending: &ui::CardEnding) {
        self.0.extend(ending.dismiss.clone());
    }
}

pub(crate) struct Home {
    words: Words,
    link: Link,
    thumbnails: Thumbnails,
    window: adw::ApplicationWindow,
    stack: gtk::Stack,
    store: gio::ListStore,
    selection: gtk::SingleSelection,
    grid: gtk::GridView,
    problem_page: adw::StatusPage,
    problem_slot: gtk::Box,
    hidden_menu: gtk::Box,
    empty_list: gtk::Box,
    machines: RefCell<Vec<ui::Machine>>,
    cards: RefCell<HashMap<String, glib::WeakRef<gtk::Box>>>,
    chips: RefCell<HashMap<String, Chip>>,
    pulses: RefCell<HashMap<String, Pulse>>,
    endings: RefCell<Endings>,
}

impl Home {
    pub(crate) fn new(app: &adw::Application, words: Words, link: Link, thumbnails: Thumbnails) -> Rc<Self> {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::new(Some(store.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let factory = gtk::SignalListItemFactory::new();
        let grid = gtk::GridView::new(Some(selection.clone()), Some(factory.clone()));
        grid.set_single_click_activate(true);
        grid.set_max_columns(MAX_COLUMNS);
        grid.set_vscroll_policy(gtk::ScrollablePolicy::Natural);
        grid.add_css_class("machine-grid");
        grid.set_margin_top(px(space::L));
        grid.set_margin_bottom(px(space::L));
        grid.set_margin_start(px(space::L));
        grid.set_margin_end(px(space::L));
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&grid)
            .vexpand(true)
            .build();
        let empty_list = gtk::Box::new(gtk::Orientation::Vertical, px(space::S));
        empty_list.set_halign(gtk::Align::Center);
        let empty = adw::StatusPage::builder()
            .icon_name("computer-symbolic")
            .description(words.get("home.empty"))
            .child(&empty_list)
            .build();
        let problem_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        problem_slot.set_halign(gtk::Align::Center);
        let problem_page = adw::StatusPage::builder()
            .icon_name("network-offline-symbolic")
            .child(&problem_slot)
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&scroller, Some(GRID));
        stack.add_named(&empty, Some(EMPTY));
        stack.add_named(&problem_page, Some(PROBLEM));
        stack.add_named(&gtk::Box::new(gtk::Orientation::Vertical, 0), Some(NOTHING));
        let hidden_menu = gtk::Box::new(gtk::Orientation::Vertical, px(space::XS));
        let header = adw::HeaderBar::new();
        header.set_title_widget(Some(&adw::WindowTitle::new(&words.get("home.title"), "")));
        let add = gtk::MenuButton::new();
        add.set_icon_name("list-add-symbolic");
        add.set_tooltip_text(Some(&words.get("home.add")));
        let add_popover = gtk::Popover::new();
        add_popover.set_child(Some(&hidden_menu));
        add.set_popover(Some(&add_popover));
        header.pack_start(&add);
        let settings = gtk::Button::from_icon_name("emblem-system-symbolic");
        settings.set_tooltip_text(Some(&words.get("settings.title")));
        settings.set_action_name(Some("app.settings"));
        header.pack_end(&settings);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&stack));
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(words.get("home.title"))
            .default_width(WIDTH)
            .default_height(HEIGHT)
            .content(&toolbar)
            .build();
        let home = Rc::new(Self {
            words,
            link,
            thumbnails,
            window,
            stack,
            store,
            selection,
            grid,
            problem_page,
            problem_slot,
            hidden_menu,
            empty_list,
            machines: RefCell::default(),
            cards: RefCell::default(),
            chips: RefCell::default(),
            pulses: RefCell::default(),
            endings: RefCell::default(),
        });
        home.connect(&factory);
        home
    }

    pub(crate) fn window(&self) -> &adw::ApplicationWindow {
        &self.window
    }

    fn connect(self: &Rc<Self>, factory: &gtk::SignalListItemFactory) {
        factory.connect_setup(|_, item| {
            if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
                item.set_child(Some(&gtk::Box::new(gtk::Orientation::Vertical, 0)));
            }
        });
        let weak = Rc::downgrade(self);
        factory.connect_bind(move |_, item| {
            let (Some(home), Some(item)) = (weak.upgrade(), item.downcast_ref::<gtk::ListItem>()) else {
                return;
            };
            let machine = item.item().and_downcast::<glib::BoxedAnyObject>();
            let slot = item.child().and_downcast::<gtk::Box>();
            if let (Some(machine), Some(slot)) = (machine, slot) {
                home.fill(&slot, &machine.borrow::<ui::Machine>());
            }
        });
        let weak = Rc::downgrade(self);
        self.grid.connect_activate(move |_, position| {
            if let Some(home) = weak.upgrade() {
                home.activate(position);
            }
        });
    }

    pub(crate) fn render(&self, state: &ui::AppState) {
        self.show_problem(state.problem.as_ref());
        self.stack.set_visible_child_name(page(state.home()));
        self.show_hidden(&state.hidden_machines);
        self.show_machines(&state.machines);
        self.show_endings();
    }

    fn show_endings(&self) {
        let machines = self.machines.borrow().clone();
        let due = self.endings.borrow_mut().due(&machines);
        for (machine, ending) in due {
            let cause = ending.cause.clone().unwrap_or_default();
            let (link, dismiss) = (self.link.clone(), ending.dismiss.clone().unwrap_or_default());
            let closed = move || {
                if let Some(intent) = dismiss.intent.clone() {
                    link.send(intent);
                }
            };
            if self.callout(machine, &cause.title, cause.remedy.as_ref(), closed) {
                self.endings.borrow_mut().shown(ending);
            }
        }
    }

    fn callout(
        &self,
        machine: &str,
        title: &str,
        remedy: Option<&ui::Remedy>,
        closed: impl Fn() + 'static,
    ) -> bool {
        let anchor = self.cards.borrow().get(machine).and_then(glib::WeakRef::upgrade);
        let Some(anchor) = anchor.filter(WidgetExt::is_mapped) else {
            return false;
        };
        problem::popover(self.words, &self.link, &anchor, title, remedy, closed);
        true
    }

    fn show_problem(&self, problem: Option<&ui::Problem>) {
        let Some(problem) = problem else {
            return;
        };
        self.problem_page.set_title(&problem.title);
        clear(&self.problem_slot);
        let body = problem::content(self.words, &self.link, "", problem.remedy.as_ref(), || {});
        self.problem_slot.append(&body);
    }

    fn show_hidden(&self, hidden: &[ui::HiddenMachine]) {
        for list in [&self.hidden_menu, &self.empty_list] {
            clear(list);
            if !hidden.is_empty() {
                let header = gtk::Label::new(Some(&self.words.get("home.hidden")));
                header.add_css_class("dim-label");
                header.add_css_class("caption-heading");
                header.set_xalign(0.0);
                list.append(&header);
            }
            for machine in hidden {
                list.append(&self.hidden_row(machine));
            }
            if !hidden.is_empty() {
                list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            let install = gtk::Button::with_label(&self.words.get("home.install"));
            install.add_css_class("flat");
            let link = self.link.clone();
            install
                .connect_clicked(move |_| link.send(ui::intent::Intent::OpenHelp("home.install".to_owned())));
            list.append(&install);
        }
    }

    fn hidden_row(&self, machine: &ui::HiddenMachine) -> gtk::Button {
        let row = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let name = gtk::Label::new(Some(&machine.name));
        name.set_xalign(0.0);
        let reason = gtk::Label::new(Some(&machine.reason));
        reason.set_xalign(0.0);
        reason.add_css_class("dim-label");
        reason.add_css_class("caption");
        row.append(&name);
        row.append(&reason);
        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.set_child(Some(&row));
        let (words, link) = (self.words, self.link.clone());
        let (title, remedy) = (machine.title.clone(), machine.remedy.clone());
        button.connect_clicked(move |button| {
            problem::popover(words, &link, button, &title, remedy.as_ref(), || {});
        });
        button
    }

    fn show_machines(&self, machines: &[ui::Machine]) {
        let previous = self.machines.replace(machines.to_vec());
        let same_order = previous.len() == machines.len()
            && previous.iter().zip(machines).all(|(old, new)| old.id == new.id);
        if same_order {
            for (position, (old, new)) in previous.iter().zip(machines).enumerate() {
                if old != new {
                    let position = u32::try_from(position).unwrap_or(u32::MAX);
                    self.store
                        .splice(position, 1, &[glib::BoxedAnyObject::new(new.clone())]);
                }
            }
        } else {
            let items: Vec<glib::BoxedAnyObject> = machines
                .iter()
                .map(|machine| glib::BoxedAnyObject::new(machine.clone()))
                .collect();
            self.store.splice(0, self.store.n_items(), &items);
        }
        if machines.len() == 1 {
            self.selection.set_selected(0);
        }
        let ids: Vec<&str> = machines.iter().map(|machine| machine.id.as_str()).collect();
        self.pulses
            .borrow_mut()
            .retain(|id, _| ids.contains(&id.as_str()));
        self.chips.borrow_mut().retain(|id, _| ids.contains(&id.as_str()));
    }

    fn fill(self: &Rc<Self>, slot: &gtk::Box, machine: &ui::Machine) {
        clear(slot);
        let built = card::build(machine, &self.thumbnails);
        if machine.ending.is_some() {
            let weak = Rc::downgrade(self);
            built.root.connect_map(move |_| {
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    if let Some(home) = weak.upgrade() {
                        home.show_endings();
                    }
                });
            });
        }
        let link = self.link.clone();
        let id = machine.id.clone();
        let hover = gtk::EventControllerMotion::new();
        hover.connect_enter(move |_, _, _| link.send(ui::intent::Intent::FocusMachine(id.clone())));
        built.root.add_controller(hover);
        let menu = gtk::GestureClick::new();
        menu.set_button(3);
        let (words, link, owned) = (self.words, self.link.clone(), machine.clone());
        menu.connect_pressed(move |gesture, _, _, _| {
            if let Some(anchor) = gesture.widget() {
                context_menu(words, &link, &anchor, &owned);
            }
        });
        built.root.add_controller(menu);
        slot.append(&built.root);
        self.cards
            .borrow_mut()
            .insert(machine.id.clone(), built.root.downgrade());
        if let Some(chip) = built.chip {
            self.pulse(machine, &chip);
            self.chips.borrow_mut().insert(machine.id.clone(), chip);
        }
    }

    fn pulse(&self, machine: &ui::Machine, chip: &Chip) {
        let now = glib::monotonic_time();
        let mut pulses = self.pulses.borrow_mut();
        let seen = pulses.entry(machine.id.clone()).or_insert(Pulse {
            value: machine.input_pulse,
            shown_us: 0,
        });
        let interval = i64::from(presence::pulse::MIN_INTERVAL_MS) * 1000;
        if seen.value != machine.input_pulse && now - seen.shown_us >= interval {
            chip.pulse();
            seen.shown_us = now;
        }
        seen.value = machine.input_pulse;
    }

    fn activate(&self, position: u32) {
        let machine = self
            .machines
            .borrow()
            .get(usize::try_from(position).unwrap_or(usize::MAX))
            .cloned();
        let Some(machine) = machine else {
            return;
        };
        if let Some(problem) = &machine.problem {
            self.callout(&machine.id, &problem.title, problem.remedy.as_ref(), || {});
        } else if let Some(intent) = machine.primary_action.and_then(|action| action.intent) {
            self.link.send(intent);
        }
    }
}

fn context_menu(words: Words, link: &Link, anchor: &gtk::Widget, machine: &ui::Machine) {
    let column = gtk::Box::new(gtk::Orientation::Vertical, px(space::XS));
    let face = machine.card.clone().unwrap_or_default();
    let status = gtk::Label::new(Some(&face.status));
    status.add_css_class("dim-label");
    status.set_xalign(0.0);
    column.append(&status);
    let popover = gtk::Popover::new();
    let menu = machine.menu.clone().unwrap_or_default();
    let entries = [
        ("card.menu.view_only", menu.view_only),
        ("card.menu.forget_host_key", menu.forget_host_key),
        ("card.menu.forget_machine", menu.forget_machine),
    ];
    for (key, intent) in entries
        .into_iter()
        .filter_map(|(key, intent)| Some((key, intent?.intent?)))
    {
        let button = gtk::Button::with_label(&words.get(key));
        button.add_css_class("flat");
        let (link, weak) = (link.clone(), popover.downgrade());
        button.connect_clicked(move |_| {
            link.send(intent.clone());
            if let Some(popover) = weak.upgrade() {
                popover.popdown();
            }
        });
        column.append(&button);
    }
    popover.set_child(Some(&column));
    popover.set_parent(anchor);
    popover.connect_closed(|popover| {
        let popover = popover.clone();
        glib::idle_add_local_once(move || popover.unparent());
    });
    popover.popup();
}

fn page(layout: ui::HomeLayout) -> &'static str {
    match layout {
        ui::HomeLayout::Grid => GRID,
        ui::HomeLayout::Empty => EMPTY,
        ui::HomeLayout::Problem => PROBLEM,
        ui::HomeLayout::Pairing | ui::HomeLayout::Unspecified => NOTHING,
    }
}

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::fixture;

    fn ending(session: u64, title: &str) -> ui::CardEnding {
        ui::CardEnding {
            cause: Some(ui::EndCause {
                title: title.to_owned(),
                ..ui::EndCause::default()
            }),
            dismiss: Some(ui::Intent {
                intent: Some(ui::intent::Intent::DismissSession(session)),
            }),
        }
    }

    fn machine(id: &str, ending: Option<ui::CardEnding>) -> ui::Machine {
        ui::Machine {
            id: id.to_owned(),
            ending,
            ..ui::Machine::default()
        }
    }

    fn state(language: &str, name: &str) -> ui::AppState {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../design/states/generated")
            .join(language)
            .join(format!("{name}.json"));
        fixture::load(&path).unwrap()
    }

    #[test]
    fn each_home_layout_shows_its_own_page_and_one_without_a_page_shows_nothing() {
        let cases = [
            (ui::HomeLayout::Grid, GRID),
            (ui::HomeLayout::Empty, EMPTY),
            (ui::HomeLayout::Problem, PROBLEM),
            (ui::HomeLayout::Pairing, NOTHING),
            (ui::HomeLayout::Unspecified, NOTHING),
        ];
        for (layout, expected) in cases {
            assert_eq!(page(layout), expected, "{layout:?}");
        }
    }

    #[test]
    fn the_home_fixtures_open_on_the_page_of_the_layout_the_core_chose() {
        let cases = [
            ("home-many", GRID),
            ("home-empty", EMPTY),
            ("home-unreachable", EMPTY),
            ("problem-tailscale-stopped", PROBLEM),
            ("problem-host-not-manageable", PROBLEM),
        ];
        for language in ["en", "ko"] {
            for (name, expected) in cases {
                assert_eq!(page(state(language, name).home()), expected, "{language} {name}");
            }
        }
    }

    #[test]
    fn an_ending_is_due_on_its_card_until_it_has_been_shown() {
        let machines = [
            machine("nMac", Some(ending(7, "Now viewing on iPad"))),
            machine("nPc", None),
        ];
        let mut endings = Endings::default();
        let due = endings.due(&machines);
        assert_eq!(due, [("nMac", &ending(7, "Now viewing on iPad"))]);
        assert_eq!(endings.due(&machines).len(), 1);
        endings.shown(&ending(7, "Now viewing on iPad"));
        assert_eq!(endings.due(&machines), []);
    }

    #[test]
    fn an_ending_that_left_its_card_is_due_again_when_the_session_ends_again() {
        let ended = [machine("nMac", Some(ending(7, "Now viewing on iPad")))];
        let mut endings = Endings::default();
        endings.shown(&ending(7, "Now viewing on iPad"));
        assert_eq!(endings.due(&[machine("nMac", None)]), []);
        assert_eq!(endings.due(&ended).len(), 1);
    }

    #[test]
    fn a_session_taken_over_leaves_its_words_and_dismissal_on_its_card() {
        let state = state("ko", "session-ended-taken-over");
        let mut endings = Endings::default();
        let [(machine, ending)] = endings.due(&state.machines)[..] else {
            panic!("one ending");
        };
        let cause = ending.cause.clone().unwrap_or_default();
        assert_eq!(state.sessions, []);
        assert_eq!(machine, "nMacMiniCNTRL");
        assert_eq!(cause.title, "MacBook Air에서 이어서 보고 있어요");
        assert_eq!(
            cause.remedy.map(|remedy| remedy.text).as_deref(),
            Some("여기서 다시 보기")
        );
        assert_eq!(
            ending.dismiss.clone().and_then(|dismiss| dismiss.intent),
            Some(ui::intent::Intent::DismissSession(7))
        );
    }

    #[test]
    fn every_ending_in_the_fixtures_is_due_with_words_and_dismisses_a_session_without_a_window() {
        for language in ["en", "ko"] {
            let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../design/states/generated")
                .join(language);
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                let state = fixture::load(&path).unwrap();
                let windows: Vec<u64> = state.sessions.iter().map(|session| session.id).collect();
                for (_, ending) in Endings::default().due(&state.machines) {
                    let title = ending.cause.as_ref().map_or("", |cause| cause.title.as_str());
                    assert!(!title.is_empty(), "{}", path.display());
                    let Some(ui::intent::Intent::DismissSession(id)) =
                        ending.dismiss.as_ref().and_then(|dismiss| dismiss.intent.clone())
                    else {
                        panic!("{} has an ending without its dismissal", path.display());
                    };
                    assert!(!windows.contains(&id), "{}", path.display());
                }
            }
        }
    }
}
