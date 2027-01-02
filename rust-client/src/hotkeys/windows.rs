//! Windows: the bound keys' state, read many times a second.
//!
//! `GetAsyncKeyState` tells whether a key is down whichever window has
//! focus. Only the bound keys are ever asked about, so nothing else you type
//! reaches the client, and no other application waits on us, as it would on
//! a keyboard hook. A key isn't taken from the application that has focus.
//! Windows hides keys pressed in a window that runs as administrator.
use super::{DEAFEN, Event, MUTE, Shortcut, TALK, label};
use std::time::Duration;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
    VK_F1, VK_HOME, VK_INSERT, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
    VK_NEXT, VK_OEM_3, VK_PAUSE, VK_PRIOR, VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT,
    VK_RWIN, VK_SCROLL, VK_SHIFT, VK_SNAPSHOT, VK_SPACE, VK_TAB, VK_UP, VkKeyScanW,
};

type Out = iced::futures::channel::mpsc::Sender<Event>;
/// Quick enough not to clip a word, rare enough to cost nothing.
const EVERY: Duration = Duration::from_millis(15);

pub(super) async fn run(shortcuts: &[Shortcut], out: &mut Out) -> Result<(), String> {
    use iced::futures::SinkExt;
    let mut combos = Vec::new();
    let mut ready = super::Bound::default();
    for shortcut in shortcuts {
        match Combo::parse(&shortcut.trigger, shortcut.id != TALK) {
            Ok(combo) => {
                let name = Some(label(&shortcut.trigger));
                match shortcut.id {
                    TALK => ready.talk = name,
                    MUTE => ready.mute = name,
                    _ => ready.deafen = name,
                }
                combos.push((shortcut.id, combo, false));
            }
            // A toggle this keyboard can't press mustn't take push to talk
            // down with it.
            Err(why) if shortcut.id == TALK => return Err(why),
            Err(why) => eprintln!("Desktop-wide {} is off: {why}", shortcut.id),
        }
    }
    out.send(Event::Ready(ready))
        .await
        .map_err(|e| e.to_string())?;
    let mut tick = tokio::time::interval(EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        for (id, combo, was) in &mut combos {
            let now = combo.held(down);
            if now == *was {
                continue;
            }
            *was = now;
            let event = match *id {
                TALK => Event::Talk(now),
                MUTE if now => Event::ToggleMute,
                DEAFEN if now => Event::ToggleDeafen,
                _ => continue,
            };
            if out.send(event).await.is_err() {
                return Ok(());
            }
        }
    }
}

fn down(key: u16) -> bool {
    // SAFETY: a plain call; the sign bit says the key is down now.
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

/// A trigger as virtual keys.
#[derive(Debug, PartialEq, Eq)]
struct Combo {
    key: u16,
    /// For each modifier it needs, the keys that are it.
    modifiers: Vec<&'static [u16]>,
    /// For a toggle, the other modifiers, none of which may be held: Ctrl+M
    /// mustn't fire on Ctrl+Shift+M, which may be the window's own Toggle
    /// mute. Push to talk keeps holding whatever else is pressed.
    excluded: Vec<u16>,
}
const SHIFT: &[u16] = &[VK_SHIFT];
const CTRL: &[u16] = &[VK_CONTROL];
const ALT: &[u16] = &[VK_MENU];
const LOGO: &[u16] = &[VK_LWIN, VK_RWIN];
impl Combo {
    /// From the XDG shortcuts format ("CTRL+SHIFT+m", "Control_R").
    fn parse(trigger: &str, toggle: bool) -> Result<Self, String> {
        let mut parts: Vec<&str> = trigger.split('+').map(str::trim).collect();
        let name = parts
            .pop()
            .filter(|k| !k.is_empty())
            .ok_or_else(|| format!("no key in {trigger}"))?;
        let modifiers = parts
            .into_iter()
            .map(|m| match m.to_ascii_uppercase().as_str() {
                "SHIFT" => Ok(SHIFT),
                "CTRL" => Ok(CTRL),
                "ALT" => Ok(ALT),
                "LOGO" => Ok(LOGO),
                _ => Err(format!("unknown modifier {m} in {trigger}")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let key = key(name).ok_or_else(|| format!("unsupported key {name} in {trigger}"))?;
        let excluded = if toggle {
            [SHIFT, CTRL, ALT, LOGO]
                .into_iter()
                .filter(|m| !modifiers.contains(m))
                .filter(|m| !m.contains(&generic(key)))
                .flatten()
                .copied()
                .collect()
        } else {
            vec![]
        };
        Ok(Self {
            key,
            modifiers,
            excluded,
        })
    }
    fn held(&self, down: impl Fn(u16) -> bool) -> bool {
        down(self.key)
            && self.modifiers.iter().all(|m| m.iter().any(|&k| down(k)))
            && !self.excluded.iter().any(|&k| down(k))
    }
}

/// The key that's down with either side's modifier, for one side's.
fn generic(key: u16) -> u16 {
    match key {
        VK_LSHIFT | VK_RSHIFT => VK_SHIFT,
        VK_LCONTROL | VK_RCONTROL => VK_CONTROL,
        VK_LMENU | VK_RMENU => VK_MENU,
        key => key,
    }
}

/// The virtual key of a trigger's key name.
fn key(name: &str) -> Option<u16> {
    let named = match name {
        "Control_R" => VK_RCONTROL,
        "Control_L" => VK_LCONTROL,
        "Shift_R" => VK_RSHIFT,
        "Shift_L" => VK_LSHIFT,
        "Alt_R" | "ISO_Level3_Shift" => VK_RMENU,
        "Alt_L" => VK_LMENU,
        "Super_R" => VK_RWIN,
        "Super_L" => VK_LWIN,
        "Caps_Lock" => VK_CAPITAL,
        "Pause" => VK_PAUSE,
        "Scroll_Lock" => VK_SCROLL,
        "Print" => VK_SNAPSHOT,
        "Insert" => VK_INSERT,
        "Menu" => 0x5d, // VK_APPS
        "Home" => VK_HOME,
        "End" => VK_END,
        "Prior" => VK_PRIOR,
        "Next" => VK_NEXT,
        "Up" => VK_UP,
        "Down" => VK_DOWN,
        "Left" => VK_LEFT,
        "Right" => VK_RIGHT,
        "Return" => VK_RETURN,
        "Tab" => VK_TAB,
        "BackSpace" => VK_BACK,
        "Delete" => VK_DELETE,
        "Escape" => VK_ESCAPE,
        "space" => VK_SPACE,
        "grave" => VK_OEM_3,
        _ => 0,
    };
    if named != 0 {
        return Some(named);
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u16>().ok())
        && (1..=24).contains(&n)
    {
        return Some(VK_F1 + n - 1);
    }
    let mut chars = name.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if !c.is_ascii_graphic() {
        return None;
    }
    // The key that types it on this keyboard layout; letters and digits
    // are their own virtual keys on a layout without them.
    // SAFETY: a plain call.
    let typed = unsafe { VkKeyScanW(c.to_ascii_lowercase() as u16) };
    if typed != -1 {
        return Some(typed as u16 & 0xff);
    }
    c.is_ascii_alphanumeric()
        .then(|| c.to_ascii_uppercase() as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_become_virtual_keys_and_toggles_want_exactly_their_modifiers() {
        let talk = Combo::parse("Control_R", false).unwrap();
        assert!(talk.held(|k| [VK_RCONTROL, VK_CONTROL, VK_SHIFT].contains(&k)));
        assert!(!talk.held(|k| [VK_LCONTROL, VK_CONTROL].contains(&k)));
        let mute = Combo::parse("CTRL+SHIFT+F9", true).unwrap();
        let held = [VK_CONTROL, VK_LCONTROL, VK_SHIFT, VK_F1 + 8];
        assert!(mute.held(|k| held.contains(&k)));
        assert!(!mute.held(|k| held.contains(&k) || k == VK_MENU));
        assert!(!mute.held(|k| held[..2].contains(&k) || k == VK_F1 + 8));
        // A modifier bound alone doesn't exclude itself.
        let alone = Combo::parse("Control_R", true).unwrap();
        assert!(alone.held(|k| [VK_RCONTROL, VK_CONTROL].contains(&k)));
        assert!(Combo::parse("HYPER+a", false).is_err());
        assert!(Combo::parse("CTRL+", false).is_err());
        assert_eq!(key("m"), Some(u16::from(b'M')));
    }

    /// Presses the script sends with another window focused.
    #[tokio::test]
    #[ignore = "needs a display: run scripts/qa_windows_calls.py --devices"]
    async fn keys_are_heard_whatever_has_focus() {
        use iced::futures::StreamExt;
        let shortcut = |id, trigger: &str| Shortcut {
            id,
            trigger: trigger.into(),
        };
        let keys = [shortcut(TALK, "Control_R"), shortcut(MUTE, "CTRL+SHIFT+F9")];
        let (mut out, mut events) = iced::futures::channel::mpsc::channel(8);
        let listening = tokio::spawn(async move { run(&keys, &mut out).await });
        let end = tokio::time::Instant::now() + Duration::from_secs(12);
        let mut seen = vec![];
        while let Ok(Some(event)) = tokio::time::timeout_at(end, events.next()).await {
            println!("QA key {event:?}");
            seen.push(format!("{event:?}"));
            if seen.len() == 4 {
                break;
            }
        }
        listening.abort();
        assert!(seen[0].starts_with("Ready"), "{seen:?}");
        assert_eq!(seen[1..], ["Talk(true)", "Talk(false)", "ToggleMute"]);
    }
}
