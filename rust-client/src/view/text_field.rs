//! The edit menu belongs to the field, so selections survive opening it and
//! even fields inside a dialog or a scrolling list get their own menu.
use super::{
    El, Msg,
    context_menu::{EditMenu, menu_key},
};
use crate::context_menu::Event as MenuEvent;
use iced::{
    Event as UiEvent, Length, Padding, Pixels, Rectangle, Renderer, Size, Task, Theme, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer, text,
        widget::{self, Id, Operation, Tree, tree},
    },
    widget::{TextInput, text_editor, text_input},
};
use std::{
    any::Any,
    rc::Rc,
    sync::{Arc, Weak},
};

type OnInput<'a> = Rc<dyn Fn(String) -> Msg + 'a>;
type InputState = text_input::State<<Renderer as text::Renderer>::Paragraph>;
type EditorState = text_editor::State<text::highlighter::PlainText>;

/// Keep Iced's normal input builder and change handler for both typing and
/// menu edits. Password masking also controls what may leave the field.
pub(super) fn edit_input<'a>(placeholder: &str, value: &str) -> Input<'a> {
    Input {
        widget: text_input(placeholder, value),
        value: value.to_owned(),
        secure: false,
        change: None,
    }
}

pub(super) struct Input<'a> {
    widget: TextInput<'a, Msg>,
    value: String,
    secure: bool,
    change: Option<OnInput<'a>>,
}

impl<'a> Input<'a> {
    pub(super) fn on_input(self, change: impl Fn(String) -> Msg + 'a) -> Self {
        self.on_input_maybe(Some(change))
    }
    pub(super) fn on_input_maybe(mut self, change: Option<impl Fn(String) -> Msg + 'a>) -> Self {
        self.change = change.map(|f| Rc::new(f) as _);
        self
    }
    pub(super) fn secure(mut self, secure: bool) -> Self {
        self.secure = secure;
        self.widget = self.widget.secure(secure);
        self
    }
    pub(super) fn id(mut self, id: impl Into<Id>) -> Self {
        self.widget = self.widget.id(id);
        self
    }
    pub(super) fn width(mut self, width: impl Into<Length>) -> Self {
        self.widget = self.widget.width(width);
        self
    }
    pub(super) fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.widget = self.widget.padding(padding);
        self
    }
    pub(super) fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.widget = self.widget.size(size);
        self
    }
    pub(super) fn style(
        mut self,
        style: impl Fn(&Theme, text_input::Status) -> text_input::Style + 'a,
    ) -> Self {
        self.widget = self.widget.style(style);
        self
    }
    pub(super) fn on_submit(self, msg: Msg) -> Self {
        self.on_submit_maybe(Some(msg))
    }
    pub(super) fn on_submit_maybe(mut self, msg: Option<Msg>) -> Self {
        self.widget = self.widget.on_submit_maybe(msg);
        self
    }
    #[cfg(target_arch = "wasm32")]
    pub(super) fn on_paste(mut self, paste: impl Fn(String) -> Msg + 'a) -> Self {
        self.widget = self.widget.on_paste(paste);
        self
    }
}

impl<'a> From<Input<'a>> for El<'a> {
    fn from(input: Input<'a>) -> Self {
        let Some(change) = input.change else {
            return input.widget.into();
        };
        let typing = change.clone();
        El::new(Field {
            inner: input.widget.on_input(move |s| typing(s)).into(),
            kind: Kind::Single {
                value: input.value,
                secure: input.secure,
                change,
            },
            menu: None,
        })
    }
}

pub(super) fn editor<'a>(
    widget: iced::widget::TextEditor<'a, text::highlighter::PlainText, Msg>,
    content: &'a text_editor::Content,
    change: fn(text_editor::Action) -> Msg,
    paste: Option<Msg>,
) -> El<'a> {
    El::new(Field {
        inner: widget.on_action(change).into(),
        kind: Kind::Multi {
            content,
            change,
            paste,
        },
        menu: None,
    })
}

enum Kind<'a> {
    Single {
        value: String,
        secure: bool,
        change: OnInput<'a>,
    },
    Multi {
        content: &'a text_editor::Content,
        change: fn(text_editor::Action) -> Msg,
        paste: Option<Msg>,
    },
}

#[derive(Clone)]
pub(crate) enum Command {
    Close,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
    #[cfg(target_arch = "wasm32")]
    Insert(String),
}

#[derive(Clone)]
pub(crate) enum Event {
    Focus(Weak<Id>),
    Choose(Id, Command),
    #[cfg(target_arch = "wasm32")]
    ReadClipboard(Id),
}

fn message(event: Event) -> Msg {
    Msg::ContextMenu(MenuEvent::TextField(event))
}

impl Event {
    pub(crate) fn task(self) -> Task<Msg> {
        #[cfg(target_arch = "wasm32")]
        if let Self::ReadClipboard(id) = self {
            let clipboard = web_sys::window().unwrap().navigator().clipboard();
            return Task::perform(
                wasm_bindgen_futures::JsFuture::from(clipboard.read_text()),
                move |v| {
                    v.ok()
                        .and_then(|v| v.as_string())
                        .map_or(Msg::ClipboardResult(false), |s| {
                            message(Self::Choose(id.clone(), Command::Insert(s)))
                        })
                },
            );
        }
        widget::operate(self)
    }
}

impl Operation<Msg> for Event {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<Msg>)) {
        visit(self);
    }
    fn custom(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn Any) {
        let Some(state) = state.downcast_mut::<State>() else {
            return;
        };
        if let Self::Focus(id) = self {
            state.skip_inner = id
                .upgrade()
                .is_some_and(|id| state.session.as_ref() == Some(&id));
        }
        if let Self::Choose(id, command) = self
            && state.session.as_ref() == Some(id)
        {
            state.pending = Some(command.clone());
        }
    }
    fn focusable(
        &mut self,
        _: Option<&Id>,
        _: Rectangle,
        field: &mut dyn widget::operation::Focusable,
    ) {
        if matches!(self, Self::Focus(_)) {
            field.unfocus();
        }
    }
}

struct Field<'a> {
    inner: El<'a>,
    kind: Kind<'a>,
    menu: Option<EditMenu>,
}

struct State {
    skip_inner: bool,
    // A fresh token on every opening. Late clipboard results cannot be
    // delivered to another field or to a later menu in the same field.
    session: Option<Id>,
    // The global key handler holds a weak reference only while this popup
    // exists. Removing the field (e.g. closing a dialog) drops it too.
    at: Option<(Vector, Arc<Id>)>,
    pending: Option<Command>,
    tree: Tree,
    focus: Option<usize>,
    pressed: bool,
}

impl Field<'_> {
    fn focused(&self, tree: &Tree) -> bool {
        match self.kind {
            Kind::Single { .. } => tree.state.downcast_ref::<InputState>().is_focused(),
            Kind::Multi { .. } => tree.state.downcast_ref::<EditorState>().is_focused(),
        }
    }
    fn selection(&self, tree: &Tree) -> bool {
        match &self.kind {
            Kind::Single { value, .. } => tree
                .state
                .downcast_ref::<InputState>()
                .cursor()
                .selection(&text_input::Value::new(value))
                .is_some(),
            // Double-click word and triple-click line selections can have
            // identical cursor endpoints; ask for the actual selected text.
            Kind::Multi { content, .. } => content.selection().is_some_and(|s| !s.is_empty()),
        }
    }
    fn edit(
        &self,
        command: Command,
        tree: &mut Tree,
        state: &mut State,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
    ) {
        let Some(session) = state.session.take() else {
            return;
        };
        if !self.focused(tree) {
            return;
        }
        let insert = match command {
            Command::Paste => {
                if let Kind::Multi {
                    paste: Some(msg), ..
                } = &self.kind
                {
                    shell.publish(msg.clone());
                    return;
                }
                #[cfg(target_arch = "wasm32")]
                {
                    state.session = Some(session.clone());
                    shell.publish(message(Event::ReadClipboard(session)));
                    return;
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let _ = session;
                    let Some(s) = _clipboard.read(iced::advanced::clipboard::Kind::Standard) else {
                        return;
                    };
                    Some(s)
                }
            }
            #[cfg(target_arch = "wasm32")]
            Command::Insert(ref s) => Some(s.clone()),
            Command::Close => return,
            _ => None,
        };
        let copy = |s: String, shell: &mut Shell<'_, Msg>| {
            shell.publish(Msg::ContextMenu(MenuEvent::Copy(s)))
        };
        match &self.kind {
            Kind::Single {
                value,
                secure,
                change,
            } => {
                let input = tree.state.downcast_mut::<InputState>();
                if matches!(command, Command::SelectAll) {
                    input.select_all();
                    return;
                }
                let mut value = text_input::Value::new(value);
                let cursor = input.cursor();
                let (start, end) = match cursor.state(&value) {
                    text_input::cursor::State::Index(i) if insert.is_some() => (i, i),
                    text_input::cursor::State::Selection { start, end } => {
                        (start.min(end), start.max(end))
                    }
                    _ => return,
                };
                if matches!(command, Command::Copy | Command::Cut) {
                    if *secure {
                        return;
                    }
                    copy(value.select(start, end).to_string(), shell);
                    if matches!(command, Command::Copy) {
                        return;
                    }
                }
                value.remove_many(start, end);
                let mut caret = start;
                if let Some(s) = insert {
                    let added = text_input::Value::new(
                        &s.chars().filter(|c| !c.is_control()).collect::<String>(),
                    );
                    if added.is_empty() {
                        return;
                    }
                    caret += added.len();
                    value.insert_many(start, added);
                }
                input.move_cursor_to(caret);
                shell.publish(change(value.to_string()));
            }
            Kind::Multi {
                content, change, ..
            } => {
                use text_editor::{Action, Edit};
                let action = if let Some(s) = insert {
                    if s.is_empty() {
                        return;
                    }
                    Action::Edit(Edit::Paste(s.into()))
                } else if matches!(command, Command::SelectAll) {
                    Action::SelectAll
                } else {
                    let Some(s) = content.selection().filter(|s| !s.is_empty()) else {
                        return;
                    };
                    if matches!(command, Command::Copy | Command::Cut) {
                        copy(s, shell);
                        if matches!(command, Command::Copy) {
                            return;
                        }
                    }
                    Action::Edit(Edit::Delete)
                };
                shell.publish(change(action));
            }
        }
    }
}

impl Widget<Msg, Theme, Renderer> for Field<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State {
            skip_inner: false,
            session: None,
            at: None,
            pending: None,
            tree: Tree::empty(),
            focus: None,
            pressed: false,
        })
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.inner)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.inner]);
    }
    fn size(&self) -> Size<Length> {
        self.inner.as_widget().size()
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.inner
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.inner.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.inner.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        op: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<State>();
        op.custom(None, layout.bounds(), state);
        if std::mem::take(&mut state.skip_inner) {
            return;
        }
        self.inner
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, op);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &UiEvent,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let inner = &mut tree.children[0];
        if let Some(command) = state.pending.take() {
            if state.at.take().is_some() {
                shell.invalidate_layout();
            }
            self.edit(command, inner, state, clipboard, shell);
            shell.request_redraw();
        }
        let right = matches!(
            event,
            UiEvent::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
        );
        let keyboard = menu_key(event) && self.focused(inner);
        if !shell.is_event_captured()
            && (keyboard || (right && cursor.is_over(layout.bounds()) && cursor.is_over(*viewport)))
        {
            if !(keyboard || self.focused(inner) && self.selection(inner)) {
                // Use the field's own hit testing, including padding, scroll
                // offset and wrapping. A selection stays intact for Cut/Copy.
                for click in [
                    mouse::Event::ButtonPressed(mouse::Button::Left),
                    mouse::Event::ButtonReleased(mouse::Button::Left),
                ] {
                    self.inner.as_widget_mut().update(
                        inner,
                        &UiEvent::Mouse(click),
                        layout,
                        cursor,
                        renderer,
                        clipboard,
                        shell,
                        viewport,
                    );
                }
            }
            let session = Arc::new(Id::unique());
            self.menu = None;
            let at = if keyboard {
                Vector::new(8., layout.bounds().height)
            } else {
                cursor.position_in(layout.bounds()).unwrap() - iced::Point::ORIGIN
            };
            state.at = Some((at, session.clone()));
            state.session = Some((*session).clone());
            state.pressed = false;
            state.focus = keyboard.then(|| {
                if self.selection(inner) && !matches!(self.kind, Kind::Single { secure: true, .. })
                {
                    0 // Cut
                } else {
                    2 // Paste
                }
            });
            shell.publish(message(Event::Focus(Arc::downgrade(&session))));
            shell.capture_event();
            shell.invalidate_layout();
            shell.request_redraw();
            return;
        }
        if matches!(
            event,
            UiEvent::Window(iced::window::Event::Unfocused)
                | UiEvent::Mouse(mouse::Event::ButtonPressed(_))
                | UiEvent::Keyboard(iced::keyboard::Event::KeyPressed { .. })
        ) {
            if state.at.take().is_some() {
                shell.invalidate_layout();
            }
            state.session = None;
        }
        self.inner.as_widget_mut().update(
            inner, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        _: &Renderer,
        _: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Msg, Theme, Renderer>> {
        let state = tree.state.downcast_mut::<State>();
        let (at, id) = state.at.as_ref()?;
        let selected = self.selection(&tree.children[0]);
        let may_copy = selected && !matches!(self.kind, Kind::Single { secure: true, .. });
        let empty = match &self.kind {
            Kind::Single { value, .. } => value.is_empty(),
            Kind::Multi { content, .. } => content.is_empty(),
        };
        let choose = |cmd| message(Event::Choose((**id).clone(), cmd));
        let menu = self.menu.get_or_insert_with(|| {
            EditMenu::new([
                ("Cut", may_copy.then(|| choose(Command::Cut))),
                ("Copy", may_copy.then(|| choose(Command::Copy))),
                ("Paste", Some(choose(Command::Paste))),
                ("Delete", selected.then(|| choose(Command::Delete))),
                ("Select All", (!empty).then(|| choose(Command::SelectAll))),
            ])
        });
        Some(menu.overlay(
            &mut state.tree,
            &mut state.focus,
            &mut state.pressed,
            layout.position() + translation + *at,
            choose(Command::Close),
        ))
    }
}
