use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    path::Path,
    rc::Rc,
};

use adw::prelude::*;
use futures::{StreamExt, channel::mpsc};
use gtk::{gdk, gio, glib};
use openremote_app::{AppError, Core};
use openremote_platform_linux::LinuxError;
use openremote_proto::ui;
use openremote_text::{Language, locale_language};

use crate::{
    args::Args,
    card::Thumbnails,
    fixture::{self, FixtureError},
    generated::tokens::{card, presence, radius},
    guide::GuideDialog,
    home::Home,
    link::Link,
    logging, notify, platform,
    session::SessionWindow,
    settings::Settings,
    setup,
    words::Words,
};

const APP_ID: &str = "ai.minocorp.openremote";
const FIXTURE_ID: &str = "ai.minocorp.openremote.Fixture";
const STYLE: &str = include_str!("style.css");

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Platform(#[from] LinuxError),
    #[error(transparent)]
    Core(#[from] AppError),
    #[error(transparent)]
    Fixture(#[from] FixtureError),
}

pub(crate) fn run(args: &Args) -> glib::ExitCode {
    logging::init();
    let words = Words(locale_language(|name| std::env::var(name).ok()));
    let id = if args.fixture.is_some() {
        FIXTURE_ID
    } else {
        APP_ID
    };
    let app = adw::Application::builder().application_id(id).build();
    let started: Rc<RefCell<Option<Rc<Store>>>> = Rc::default();
    let slot = started.clone();
    let fixture = args.fixture.clone();
    app.connect_startup(move |app| {
        load_style();
        match Store::start(app, words, fixture.as_deref()) {
            Ok(store) => {
                slot.replace(Some(store));
            }
            Err(error) => {
                tracing::error!(%error, "OpenRemote could not start");
                app.quit();
            }
        }
    });
    let slot = started.clone();
    app.connect_activate(move |_| {
        if let Some(store) = slot.borrow().as_ref() {
            store.home.window().present();
        }
    });
    app.connect_shutdown(move |_| {
        if let Some(store) = started.take() {
            store.link.shutdown();
        }
    });
    app.run_with_args(&args.rest)
}

pub(crate) struct Store {
    app: adw::Application,
    words: Words,
    link: Link,
    thumbnails: Thumbnails,
    home: Rc<Home>,
    settings: Rc<Settings>,
    sessions: RefCell<BTreeMap<u64, Rc<SessionWindow>>>,
    closed: RefCell<BTreeSet<u64>>,
    asked: Cell<bool>,
    guide: RefCell<Option<GuideDialog>>,
    visibility: Cell<Option<(bool, bool)>>,
    state: RefCell<ui::AppState>,
}

impl Store {
    fn start(app: &adw::Application, words: Words, fixture: Option<&Path>) -> Result<Rc<Self>, StartError> {
        let (words, link, thumbnails, receiver, first) = if let Some(path) = fixture {
            let state = fixture::load(path)?;
            let words = Language::from_code(&state.language).map_or(words, Words);
            let base = path.parent().map(Path::to_path_buf);
            (
                words,
                Link::fixture(),
                Thumbnails::relative_to(base),
                None,
                Some(state),
            )
        } else {
            let (platform, presenters) = platform::live(words.language())?;
            let (sender, receiver) = mpsc::unbounded();
            let core = Core::new(platform, move |message| {
                sender.unbounded_send(message).ok();
            })?;
            (
                words,
                Link::live(core, presenters),
                Thumbnails::default(),
                Some(receiver),
                None,
            )
        };
        let home = Home::new(app, words, link.clone(), thumbnails.clone());
        let store = Rc::new(Self {
            app: app.clone(),
            words,
            settings: Settings::new(words, &link),
            link,
            thumbnails,
            home,
            sessions: RefCell::default(),
            closed: RefCell::default(),
            asked: Cell::new(false),
            guide: RefCell::default(),
            visibility: Cell::new(None),
            state: RefCell::default(),
        });
        store.actions();
        store.watch(store.home.window().upcast_ref());
        if let Some(mut receiver) = receiver {
            let weak = Rc::downgrade(&store);
            glib::spawn_future_local(async move {
                while let Some(message) = receiver.next().await {
                    let Some(store) = weak.upgrade() else {
                        return;
                    };
                    store.receive(message);
                }
            });
        }
        if let Some(state) = first {
            let weak = Rc::downgrade(&store);
            glib::idle_add_local_once(move || {
                if let Some(store) = weak.upgrade() {
                    store.receive(ui::FromCore {
                        message: Some(ui::from_core::Message::State(state)),
                    });
                }
            });
        }
        Ok(store)
    }

    fn actions(self: &Rc<Self>) {
        let settings = gio::SimpleAction::new("settings", None);
        let weak = Rc::downgrade(self);
        settings.connect_activate(move |_, _| {
            if let Some(store) = weak.upgrade() {
                store.open_settings();
            }
        });
        self.app.add_action(&settings);
        let approvals = gio::SimpleAction::new("approvals", None);
        let weak = Rc::downgrade(self);
        approvals.connect_activate(move |_, _| {
            if let Some(store) = weak.upgrade() {
                store.home.window().present();
                store.open_settings();
            }
        });
        self.app.add_action(&approvals);
        let intent = gio::SimpleAction::new(notify::INTENT_ACTION, Some(glib::VariantTy::BYTE_STRING));
        let link = self.link.clone();
        intent.connect_activate(move |_, target| {
            if let Some(intent) = target.and_then(notify::intent) {
                link.send(intent);
            }
        });
        self.app.add_action(&intent);
    }

    fn open_settings(&self) {
        self.settings.render(&self.state.borrow());
        self.settings.present(self.home.window());
    }

    fn watch(self: &Rc<Self>, window: &gtk::Window) {
        let weak = Rc::downgrade(self);
        window.connect_is_active_notify(move |_| {
            if let Some(store) = weak.upgrade() {
                store.report_visibility();
            }
        });
        let weak = Rc::downgrade(self);
        window.connect_visible_notify(move |_| {
            if let Some(store) = weak.upgrade() {
                store.report_visibility();
            }
        });
    }

    fn report_visibility(&self) {
        let app_active = self.app.windows().iter().any(GtkWindowExt::is_active);
        let home_visible = self.home.window().is_visible();
        if self.visibility.replace(Some((app_active, home_visible))) != Some((app_active, home_visible)) {
            self.link.send(ui::intent::Intent::Visibility(ui::Visibility {
                app_active,
                home_visible,
            }));
        }
    }

    fn receive(self: &Rc<Self>, message: ui::FromCore) {
        match message.message {
            Some(ui::from_core::Message::State(state)) => self.render(state),
            Some(ui::from_core::Message::Notice(notice)) => notify::post(&self.app, &notice),
            Some(ui::from_core::Message::OpenUrl(url)) => self.open_url(&url),
            Some(ui::from_core::Message::Cursor(cursor)) => {
                let window = self.sessions.borrow().get(&cursor.session).cloned();
                if let (Some(window), Some(update)) = (window, cursor.update) {
                    window.cursor(&update);
                }
            }
            None => {}
        }
    }

    fn render(self: &Rc<Self>, state: ui::AppState) {
        self.home.render(&state);
        self.sync_sessions(&state);
        if self.settings.is_open() {
            self.settings.render(&state);
        }
        if state.setup.as_ref().is_some_and(|setup| setup.ask_hosting) && !self.asked.replace(true) {
            setup::ask(self.words, &self.link, self.home.window());
        }
        self.sync_guide(state.guide.as_ref());
        self.state.replace(state);
    }

    fn sync_guide(&self, wanted: Option<&ui::Guide>) {
        let same =
            self.guide.borrow().as_ref().map(GuideDialog::key) == wanted.map(|guide| guide.key.as_str());
        if same {
            return;
        }
        if let Some(open) = self.guide.take() {
            open.close();
        }
        if let Some(guide) = wanted {
            let active = self.app.active_window();
            let parent = active.unwrap_or_else(|| self.home.window().clone().upcast());
            let dialog = GuideDialog::open(self.words, &self.link, guide, parent.upcast_ref());
            self.guide.replace(Some(dialog));
        }
    }

    fn sync_sessions(self: &Rc<Self>, state: &ui::AppState) {
        let running = &state.sessions;
        let gone: Vec<Rc<SessionWindow>> = {
            let mut sessions = self.sessions.borrow_mut();
            let ids: Vec<u64> = sessions
                .keys()
                .filter(|id| !running.iter().any(|session| session.id == **id))
                .copied()
                .collect();
            ids.into_iter().filter_map(|id| sessions.remove(&id)).collect()
        };
        for window in gone {
            window.close();
        }
        for session in running {
            if self.closed.borrow().contains(&session.id) {
                continue;
            }
            let existing = self.sessions.borrow().get(&session.id).cloned();
            let window = existing.unwrap_or_else(|| self.open_session(session));
            window.render(session);
        }
    }

    fn open_session(self: &Rc<Self>, session: &ui::SessionView) -> Rc<SessionWindow> {
        let thumbnail = self.thumbnails.path(&session.thumbnail_path);
        let window = SessionWindow::open(&self.app, self.words, &self.link, session, thumbnail);
        self.watch(window.window().upcast_ref());
        let (weak, id) = (Rc::downgrade(self), session.id);
        window.window().connect_close_request(move |_| {
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(store) = weak.upgrade() {
                    store.sessions.borrow_mut().remove(&id);
                    store.closed.borrow_mut().insert(id);
                }
            });
            glib::Propagation::Proceed
        });
        window.present();
        self.sessions.borrow_mut().insert(session.id, window.clone());
        window
    }

    fn open_url(&self, url: &str) {
        let parent = self.app.active_window();
        gtk::UriLauncher::new(url).launch(parent.as_ref(), gio::Cancellable::NONE, |launched| {
            if let Err(error) = launched {
                tracing::warn!(%error, "the link did not open");
            }
        });
    }
}

fn load_style() {
    let style = STYLE
        .replace("@card_gap_half", &(card::GAP / 2.0).to_string())
        .replace("@thumb_radius", &radius::THUMB.to_string())
        .replace("@chip", &presence::CHIP.to_string())
        .replace("@capsule_radius", &radius::CAPSULE.to_string())
        .replace("@popover_radius", &radius::POPOVER.to_string());
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&style);
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}
