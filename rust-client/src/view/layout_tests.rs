//! What the window keeps as its panels, sidebar and call controls come and
//! go, checked on the real view.
use super::*;
use crate::viewer::tests::{picture, room_with};
use iced::advanced::{
    renderer::Headless,
    widget::{
        Id, Operation,
        operation::{self, Scrollable, scrollable::AbsoluteOffset},
    },
};
use iced::{Rectangle, Size, Vector};
use iced_runtime::{UserInterface, user_interface::Cache};

const HEIGHT: f32 = 700.;

async fn renderer() -> iced::Renderer {
    iced::Renderer::new(Default::default(), 16.into(), Some("tiny-skia"))
        .await
        .unwrap()
}

/// How far each scrollable is from its anchor.
struct Offset {
    timeline: Id,
    found: Option<f32>,
}

impl Operation for Offset {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        _: &mut dyn Scrollable,
    ) {
        if id == Some(&self.timeline) {
            self.found = Some(content.height - bounds.height - translation.y);
        }
    }
}

/// Which texts the view holds.
#[derive(Default)]
struct Texts(Vec<String>);

impl Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn text(&mut self, _: Option<&Id>, _: Rectangle, text: &str) {
        self.0.push(text.to_owned());
    }
}

/// Lay the app out in its window, as the shell would, and run `f` on it.
fn shown<T>(
    app: &App,
    cache: Cache,
    renderer: &mut iced::Renderer,
    f: impl FnOnce(&mut UserInterface<'_, Msg, Theme, iced::Renderer>, &iced::Renderer) -> T,
) -> (T, Cache) {
    let mut ui = UserInterface::build(app.view(), app.window_size, cache, renderer);
    let out = f(&mut ui, renderer);
    (out, ui.into_cache())
}

fn texts(app: &App, renderer: &mut iced::Renderer) -> Vec<String> {
    shown(app, Cache::new(), renderer, |ui, renderer| {
        let mut texts = Texts::default();
        ui.operate(renderer, &mut texts);
        texts.0
    })
    .0
}

#[tokio::test]
async fn a_side_panel_keeps_the_timelines_place_and_beside_it_the_composers_focus() {
    let mut renderer = renderer().await;
    for width in [1180., 960., 760., 690., 390.] {
        let (mut app, _commands) =
            room_with((1..=40).map(|n| picture(n, "@peer:h", n * 1000)).collect());
        app.window_size = Size::new(width, HEIGHT);
        let timeline = app.timeline_id();
        let place = |ui: &mut UserInterface<'_, _, _, _>, renderer: &_| {
            let mut offset = Offset {
                timeline: timeline.clone(),
                found: None,
            };
            ui.operate(renderer, &mut offset);
            offset.found.expect("the timeline stays mounted")
        };
        let ((), cache) = shown(&app, Cache::new(), &mut renderer, |ui, renderer| {
            let to = AbsoluteOffset {
                x: None,
                y: Some(900.),
            };
            ui.operate(
                renderer,
                &mut operation::scrollable::scroll_to::<()>(timeline.clone(), to),
            );
            ui.operate(
                renderer,
                &mut operation::focusable::focus::<()>("composer".into()),
            );
            assert!(place(ui, renderer) > 1., "scrolled up at {width}");
        });
        let mut cache = cache;
        for open in [true, false] {
            let _ = app.update(Msg::TogglePeople);
            assert_eq!(app.people, open);
            let (focused, next) = shown(&app, cache, &mut renderer, |ui, renderer| {
                assert!(place(ui, renderer) > 1., "kept its place at {width}");
                let mut focus = operation::focusable::is_focused("composer".into());
                ui.operate(renderer, &mut operation::black_box(&mut focus));
                matches!(focus.finish(), operation::Outcome::Some(true))
            });
            // Covered, the composer gives the keyboard up.
            let beside = width >= ONE_PANEL;
            assert_eq!(focused, beside, "the composer's focus at {width}");
            cache = next;
        }
    }
}

#[tokio::test]
async fn a_narrow_window_gives_a_room_preview_the_sidebars_place() {
    let mut renderer = renderer().await;
    let (mut app, _commands) = room_with(vec![]);
    app.window_size = Size::new(390., HEIGHT);
    let _ = app.update(Msg::ShowRooms(true));
    let has = |texts: &[String], wanted: &str| texts.iter().any(|t| t == wanted);
    assert!(has(&texts(&app, &mut renderer), "Back to conversation"));
    app.preview_listed(
        crate::joining::RoomLink {
            target: "!new:h".into(),
            via: Vec::new(),
            event: None,
        },
        crate::engine::RoomPreview {
            room_id: "!new:h".into(),
            alias: None,
            name: Some("new channel".into()),
            topic: None,
            avatar: None,
            members: 2,
            space: false,
            joined: false,
            join: crate::engine::JoinRule::Open,
        },
    );
    let now = texts(&app, &mut renderer);
    assert!(has(&now, "new channel") && has(&now, "Close"));
    assert!(!has(&now, "Back to conversation") && !has(&now, "All Rooms"));
}

#[tokio::test]
async fn a_covered_composer_takes_no_keys() {
    use iced::keyboard::{Event, Key, Location, Modifiers, key};
    let mut renderer = renderer().await;
    let press = |named, code| {
        iced::Event::Keyboard(Event::KeyPressed {
            key: Key::Named(named),
            modified_key: Key::Named(named),
            physical_key: key::Physical::Code(code),
            location: Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        })
    };
    let up = press(key::Named::ArrowUp, key::Code::ArrowUp);
    for (width, covered) in [(690., true), (1180., false)] {
        let mut mine = picture(1, "@me:h", 1);
        mine.kind = crate::engine::Kind::Text;
        mine.media = None;
        mine.text = true;
        mine.editable = true;
        let (mut app, _commands) = room_with(vec![mine]);
        app.matrix_id = "@me:h".into();
        app.window_size = Size::new(width, HEIGHT);
        let _ = app.update(Msg::TogglePeople);
        assert_eq!(app.single_panel(), covered);
        // Whether ↑ reaches the composer, focused by `focus`.
        let mut edits = |app: &App, focus: &mut dyn Operation| {
            let mut messages = Vec::new();
            let mut ui =
                UserInterface::build(app.view(), app.window_size, Cache::new(), &mut renderer);
            ui.operate(&renderer, focus);
            let _ = ui.update(
                std::slice::from_ref(&up),
                iced::mouse::Cursor::Unavailable,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            messages.iter().any(|m| matches!(m, Msg::Edit(_)))
        };
        // As closing the quick switcher does.
        let mut focus = operation::focusable::focus::<()>("composer".into());
        assert_eq!(edits(&app, &mut focus), !covered, "at {width}");
        // Its menu, which floats over the window, doesn't show either.
        app.composer_menu = true;
        let menu = texts(&app, &mut renderer)
            .iter()
            .any(|t| t == "Upload a File");
        assert_eq!(menu, !covered, "at {width}");
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn pages_that_hide_the_sidebar_keep_the_calls_controls() {
    let mut renderer = renderer().await;
    let (mut app, _backend) = crate::stage::tests::in_call();
    // Discover needs the engine.
    let (sdk, _commands) = async_channel::bounded(64);
    app.sdk = Some(sdk);
    app.call.as_mut().unwrap().stage_open = false;
    app.live.invites = vec![crate::engine::Invite {
        id: "!walk:h".into(),
        name: "walk".into(),
        ..Default::default()
    }];
    for (page, on_it) in [
        ("chat", "Earlier messages"),
        ("mentions", "Mentions inbox"),
        ("invite", "Accept"),
        ("preview", "new channel"),
        ("discover", "Find your community on Matrix"),
    ] {
        match page {
            "mentions" => drop(app.update(Msg::OpenMentions)),
            "invite" => drop(app.update(Msg::OpenInvite("!walk:h".into()))),
            "preview" => app.preview_listed(
                crate::joining::RoomLink {
                    target: "!new:h".into(),
                    via: Vec::new(),
                    event: None,
                },
                crate::engine::RoomPreview {
                    room_id: "!new:h".into(),
                    alias: None,
                    name: Some("new channel".into()),
                    topic: None,
                    avatar: None,
                    members: 2,
                    space: false,
                    joined: false,
                    join: crate::engine::JoinRule::Open,
                },
            ),
            "discover" => drop(app.update(Msg::Explore(crate::explore::Input::Open))),
            _ => {}
        }
        for width in [390., 1180.] {
            app.window_size = Size::new(width, HEIGHT);
            let texts = texts(&app, &mut renderer);
            let count = |wanted| texts.iter().filter(|t| *t == wanted).count();
            assert_eq!(count(on_it), 1, "{page} at {width}");
            assert_eq!(count("Joining voice…"), 1, "{page} at {width}");
        }
    }
}

/// How wide the text `wanted` is laid out, if the view holds it.
struct Width<'a>(&'a str, Option<f32>);

impl Operation for Width<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn text(&mut self, _: Option<&Id>, bounds: Rectangle, text: &str) {
        if text == self.0 {
            self.1 = Some(bounds.width);
        }
    }
}

#[tokio::test]
async fn narrow_windows_give_mentions_and_invites_the_sidebars_place() {
    const INTRO: &str = "Direct mentions in joined rooms, from messages readable on this device.";
    const TOPIC: &str = "Planning the walk along the river on Saturday, rain or shine.";
    let mut renderer = renderer().await;
    let (mut app, _commands) = room_with(vec![]);
    app.live.invites = vec![crate::engine::Invite {
        id: "!walk:h".into(),
        name: "walk".into(),
        topic: TOPIC.into(),
        ..Default::default()
    }];
    let has = |texts: &[String], wanted: &str| texts.iter().any(|t| t == wanted);
    for (open, wanted, back) in [
        (Msg::OpenMentions, INTRO, "Back to mentions"),
        (Msg::OpenInvite("!walk:h".into()), TOPIC, "Back to invite"),
    ] {
        app.window_size = Size::new(390., HEIGHT);
        let _ = app.update(Msg::ShowRooms(true));
        let _ = app.update(open);
        let page = texts(&app, &mut renderer);
        assert!(has(&page, wanted) && has(&page, "Rooms") && !has(&page, "All Rooms"));
        let mut width = Width(wanted, None);
        shown(&app, Cache::new(), &mut renderer, |ui, renderer| {
            ui.operate(renderer, &mut width)
        });
        assert!(width.1.unwrap() > 200., "{wanted}: {:?}", width.1);
        // To the rooms, and back to the page.
        let _ = app.update(Msg::ShowRooms(true));
        let rooms = texts(&app, &mut renderer);
        assert!(has(&rooms, back) && has(&rooms, "All Rooms"));
        let _ = app.update(Msg::ShowRooms(false));
        assert!(has(&texts(&app, &mut renderer), wanted));
        // Beside the sidebar where both fit.
        app.window_size = Size::new(760., HEIGHT);
        let page = texts(&app, &mut renderer);
        assert!(has(&page, wanted) && has(&page, "All Rooms") && !has(&page, "Rooms"));
    }
}

#[tokio::test]
async fn a_narrow_window_gives_discover_the_sidebars_place() {
    let mut renderer = renderer().await;
    let (mut app, _commands) = room_with(vec![]);
    app.window_size = Size::new(390., HEIGHT);
    let _ = app.update(Msg::ShowRooms(true));
    let _ = app.update(Msg::Explore(crate::explore::Input::Open));
    let listed = |id: &str, topic: &str| crate::engine::explore::PublicRoom {
        room_id: id.into(),
        alias: None,
        name: Some(id.into()),
        topic: Some(topic.into()),
        avatar: None,
        members: 2,
        space: false,
        voice: false,
        join: crate::engine::JoinRule::Open,
        via: Vec::new(),
    };
    const TOPIC: &str = "Planning the walk along the river on Saturday, rain or shine.";
    app.explore.page.as_mut().unwrap().rooms = vec![listed("!a:h", TOPIC), listed("!b:h", "B")];
    let has = |texts: &[String], wanted: &str| texts.iter().any(|t| t == wanted);
    let page = texts(&app, &mut renderer);
    for wanted in ["Back to rooms", "Discover", "Everything", "Spaces", "Rooms"] {
        assert_eq!(page.iter().filter(|t| *t == wanted).count(), 1, "{wanted}");
    }
    let mut width = Width(TOPIC, None);
    let ((), cache) = shown(&app, Cache::new(), &mut renderer, |ui, renderer| {
        ui.operate(renderer, &mut width);
        let mut focus = operation::focusable::focus::<()>(crate::explore::SEARCH.into());
        ui.operate(renderer, &mut focus);
    });
    assert!(width.1.unwrap() > 200., "one card in a row: {:?}", width.1);
    // A wider window brings the sidebar, and the search box keeps its keys.
    app.window_size = Size::new(960., HEIGHT);
    let (focused, _) = shown(&app, cache, &mut renderer, |ui, renderer| {
        let mut focus = operation::focusable::is_focused(crate::explore::SEARCH.into());
        ui.operate(renderer, &mut operation::black_box(&mut focus));
        matches!(focus.finish(), operation::Outcome::Some(true))
    });
    assert!(focused);
    let page = texts(&app, &mut renderer);
    assert!(has(&page, "Discover") && !has(&page, "Back to rooms"));
    // Closing it goes back to the rooms list only where that has the window.
    app.show_rooms = false;
    let _ = app.update(Msg::Explore(crate::explore::Input::Close));
    assert!(!app.show_rooms && app.explore.page.is_none());
    app.window_size = Size::new(390., HEIGHT);
    let _ = app.update(Msg::Explore(crate::explore::Input::Open));
    let _ = app.update(Msg::Explore(crate::explore::Input::Close));
    assert!(has(&texts(&app, &mut renderer), "Back to conversation"));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn call_controls_stay_on_screen_when_a_panel_hides_the_sidebar() {
    let mut renderer = renderer().await;
    let (mut app, _backend) = crate::stage::tests::in_call();
    app.live.list.insert(
        "!text".into(),
        Room {
            name: "text".into(),
            has_metadata: true,
            ..Default::default()
        },
    );
    let _ = app.update(Msg::Open("!text".into()));
    app.window_size = Size::new(960., HEIGHT);
    let status = app.call.as_ref().unwrap().label.clone();
    let count = |app: &App, renderer: &mut _| {
        texts(app, renderer)
            .iter()
            .filter(|t| **t == status)
            .count()
    };
    assert!(!app.hide_navigation());
    assert_eq!(count(&app, &mut renderer), 1, "in the sidebar");
    let _ = app.update(Msg::TogglePeople);
    assert!(app.hide_navigation());
    assert_eq!(count(&app, &mut renderer), 1, "below the chat");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_colour_game_shows_each_step_in_every_window_and_theme() {
    use crate::colour_game::{GameMsg, rules::Action, tests::Two};
    let mut renderer = renderer().await;
    let has = |app: &App, renderer: &mut _, words: &str| {
        texts(app, renderer).iter().any(|t| t.contains(words))
    };
    let sizes = [(1180., 760.), (760., 500.), (390., 844.)];
    for theme in crate::palette::Theme::ALL {
        crate::palette::set(theme);
        for (width, height) in sizes {
            let size = Size::new(width, height);
            let mut two = Two::new();
            two.app.window_size = size;
            assert!(!has(&two.app, &mut renderer, "Tint Hint"));
            two.we(GameMsg::Open(true));
            assert!(has(&two.app, &mut renderer, "How it goes"), "{size:?}");
            two.bo(Action::Join);
            two.we(GameMsg::Move(Action::Start { turns: 1 }));
            let card = two.card();
            two.we(GameMsg::Choose(card[0]));
            let colour = crate::colour_game::board::name(card[0]);
            assert!(has(
                &two.app,
                &mut renderer,
                &format!("Your colour is {colour}")
            ));
            two.we(GameMsg::Tell { aloud: true });
            assert!(has(&two.app, &mut renderer, "Waiting for"), "{size:?}");
            two.we(GameMsg::Move(Action::Skip));
            two.we(GameMsg::Move(Action::Skip));
            two.we(GameMsg::Open(false));
            assert!(!has(&two.app, &mut renderer, "Round 1 of"), "{size:?}");
        }
    }
    crate::palette::set(Default::default());
}
