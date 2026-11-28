//! Moderation history and join links (ROADMAP C3): Server Settings' Audit
//! Log, Bans and Invites tabs (server_settings.rs), read from and written
//! to the homeserver by engine/space_settings/audit.rs.
//!
//! - **Audit Log:** kicks, bans and unbans with their reasons, invites and
//!   revoked invites, role and permission changes (named as the Roles tab
//!   names them, roles.rs), name, topic, icon and banner changes, channels
//!   added and removed, address and join rule changes: who did it, to whom,
//!   where and when, filtered by who and by action as Discord's is. It's
//!   the space's and its channels' history, merged newest first, so what
//!   was done in Element shows too. Each room pages back on its own; the
//!   log shows only as far back as every room has been read, so no room's
//!   entries are missing between others', and Load Older reads further.
//!   Matrix shares room history with every member, so everyone may read
//!   it: the tab says so rather than hide it as Discord does.
//! - **Bans:** who is banned anywhere in the server, why and by whom, with
//!   Unban where this account's power levels allow it.
//! - **Invites:** the space's addresses (its `matrix.to` links) and pending
//!   invites. Matrix has no links that expire or run out, so none are
//!   offered (ROADMAP's Matrix support rule 4): removing an address is how a
//!   link is revoked, and revoking an invite kicks the invited user, as
//!   Element does.
use crate::{
    App, Msg, Request,
    engine::{
        Command, Failure,
        space_settings::{
            self as engine, Reply,
            audit::{
                self as wire, Action, AddressEdit, Addresses, CANONICAL, Entry, Listed, Membership,
                Roster,
            },
        },
    },
    moderation::Action as Moderation,
    roles::{Perm, level_name},
    server_settings::{Note, Op as SettingsOp, Tab},
};
use iced::Task;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

pub const ADDRESS_FIELD: &str = "server-address";
/// Discord's limit on a vanity URL, roughly; Matrix allows more.
pub const ADDRESS_LIMIT: usize = 64;
/// Entries shown at once; Load Older reads further.
const WANTED: usize = 30;
/// Pages read without asking, while too few entries show.
const AUTO_LOADS: u8 = 4;
/// First settings a room's creator sends this soon after creating it are
/// part of creating it: the log shows "created" instead.
const CREATION_MS: i64 = 10_000;

/// The log's action filter, Discord's names where they fit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Kick,
    Ban,
    Unban,
    Invites,
    Roles,
    Permissions,
    Settings,
    Channels,
    Addresses,
}

impl Filter {
    pub const ALL: [Self; 10] = [
        Self::All,
        Self::Kick,
        Self::Ban,
        Self::Unban,
        Self::Invites,
        Self::Roles,
        Self::Permissions,
        Self::Settings,
        Self::Channels,
        Self::Addresses,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All Actions",
            Self::Kick => "Kick Member",
            Self::Ban => "Ban Member",
            Self::Unban => "Unban Member",
            Self::Invites => "Invites",
            Self::Roles => "Update Member Roles",
            Self::Permissions => "Update Permissions",
            Self::Settings => "Update Server or Channel",
            Self::Channels => "Create or Delete Channel",
            Self::Addresses => "Update Addresses",
        }
    }
    pub fn matches(self, action: &Action) -> bool {
        match (self, action) {
            (Self::All, _) => true,
            (Self::Kick, Action::Member { change, .. }) => *change == Membership::Kick,
            (Self::Ban, Action::Member { change, .. }) => *change == Membership::Ban,
            (Self::Unban, Action::Member { change, .. }) => *change == Membership::Unban,
            (Self::Invites, Action::Member { change, .. }) => {
                matches!(change, Membership::Invite | Membership::Uninvite)
            }
            (Self::Roles, Action::Power(Some(d))) => !d.users.is_empty(),
            (Self::Permissions, Action::Power(d)) => d
                .as_ref()
                .is_none_or(|d| !d.perms.is_empty() || d.other || d.defaults.0 != d.defaults.1),
            (
                Self::Settings,
                Action::Name { .. }
                | Action::Topic { .. }
                | Action::Picture { .. }
                | Action::JoinRule { .. },
            ) => true,
            (Self::Channels, Action::Created | Action::Channel { .. }) => true,
            (Self::Addresses, Action::Addresses { .. }) => true,
            _ => false,
        }
    }
}

impl fmt::Display for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// One entry of the log's user filter: someone, or None for everyone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Who {
    pub id: Option<String>,
    pub label: String,
}

impl fmt::Display for Who {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// The three tabs' state, part of the open settings page.
#[derive(Default)]
pub struct Draft {
    pub log: Log,
    /// Bans, invites and addresses as the homeserver last gave them.
    pub roster: Option<Roster>,
    pub roster_failed: bool,
    roster_asked: u64,
    /// The log's filters: who did it, and what.
    pub actor: Option<String>,
    pub filter: Filter,
    /// A new address's local part.
    pub address: String,
}

#[derive(Default)]
pub struct Log {
    /// Each room's place in its history.
    rooms: BTreeMap<String, Cursor>,
    /// Newest first, each event once.
    entries: Vec<Entry>,
    /// Which loading this is: answers to an earlier one are dropped.
    generation: u64,
    auto: u8,
}

#[derive(Clone, Debug, Default)]
struct Cursor {
    next: Option<String>,
    oldest: Option<i64>,
    done: bool,
    failed: bool,
}

impl Log {
    /// The oldest moment every room's log reaches, or None when every room
    /// has been read to its start.
    fn frontier(&self) -> Option<i64> {
        self.rooms
            .values()
            .filter(|c| !c.done)
            .map(|c| c.oldest.unwrap_or(i64::MAX))
            .max()
    }
    pub fn more(&self) -> bool {
        self.rooms.values().any(|c| !c.done)
    }
    pub fn started(&self) -> bool {
        !self.rooms.is_empty()
    }
    /// Rooms whose history couldn't be read.
    pub fn failed(&self) -> impl Iterator<Item = &str> {
        self.rooms
            .iter()
            .filter(|(_, c)| c.failed)
            .map(|(r, _)| r.as_str())
    }
    /// Where each room's creation was, by whom.
    fn creations(&self) -> BTreeMap<&str, (&str, i64)> {
        self.entries
            .iter()
            .filter(|e| e.action == Action::Created)
            .map(|e| (e.room.as_str(), (e.sender.as_str(), e.ts)))
            .collect()
    }
    /// Part of creating its room, which the log shows as one entry: a first
    /// setting its creator sent right after creating it. A change to one,
    /// however soon, is an entry of its own.
    fn folded(e: &Entry, creations: &BTreeMap<&str, (&str, i64)>) -> bool {
        let setting = matches!(
            e.action,
            Action::Power(_)
                | Action::Name { .. }
                | Action::Topic { .. }
                | Action::Picture { .. }
                | Action::JoinRule { .. }
                | Action::Addresses { .. }
        );
        setting
            && e.initial
            && creations
                .get(e.room.as_str())
                .is_some_and(|(by, at)| *by == e.sender && (0..=CREATION_MS).contains(&(e.ts - at)))
    }
    /// Entries every room has been read far enough back for, without the
    /// settings that came with creating a room.
    pub fn shown(&self) -> Vec<&Entry> {
        let frontier = self.frontier();
        let creations = self.creations();
        self.entries
            .iter()
            .filter(|e| frontier.is_none_or(|f| e.ts >= f))
            .filter(|e| !Self::folded(e, &creations))
            .collect()
    }
    fn add(&mut self, entries: Vec<Entry>) {
        let seen: BTreeSet<String> = self.entries.iter().map(|e| e.event.clone()).collect();
        self.entries
            .extend(entries.into_iter().filter(|e| !seen.contains(&e.event)));
        self.entries
            .sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| a.event.cmp(&b.event)));
    }
}

/// A ban or an invite across the server's rooms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person<'a> {
    pub user: &'a str,
    pub name: &'a str,
    /// Each room's ban or invite.
    pub rooms: Vec<&'a Listed>,
}

impl Person<'_> {
    /// The space's own event first, then the newest.
    pub fn first(&self) -> &Listed {
        self.rooms[0]
    }
}

/// One entry, as words: bold parts are names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub parts: Vec<(String, bool)>,
    /// Lines under it: a reason, a topic, each level changed.
    pub details: Vec<String>,
}

impl Line {
    fn say(mut self, text: impl Into<String>) -> Self {
        self.parts.push((text.into(), false));
        self
    }
    fn name(mut self, text: impl Into<String>) -> Self {
        self.parts.push((text.into(), true));
        self
    }
    fn detail(mut self, text: impl Into<String>) -> Self {
        self.details.push(text.into());
        self
    }
    #[cfg(test)]
    pub fn text(&self) -> String {
        self.parts.iter().map(|(t, _)| t.as_str()).collect()
    }
}

#[derive(Clone, Debug)]
pub enum Input {
    /// Read further back.
    More,
    Actor(Option<String>),
    Filter(Filter),
    Unban(String),
    Uninvite(String),
    Address(String),
    AddAddress,
    RemoveAddress(String),
    MainAddress(String),
    Copy(String),
}

/// A request in flight.
#[derive(Clone, Debug)]
pub enum Op {
    Log(u64),
    Roster(u64),
    Write(Write),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    Unban { user: String, name: String },
    Uninvite { user: String, name: String },
    Address(AddressEdit),
}

pub fn msg(input: Input) -> Msg {
    Msg::ServerSettings(crate::server_settings::Input::Audit(input))
}

/// A local part an address may have here: letters, digits, `.`, `_`, `=`
/// or `-`. Matrix allows more; these read the same in every link.
pub fn valid_local(local: &str) -> bool {
    (1..=ADDRESS_LIMIT).contains(&local.chars().count())
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._=-".contains(c))
}

/// A `matrix.to` link to an address, as Element writes them.
pub fn address_link(alias: &str) -> String {
    format!("https://matrix.to/#/{alias}")
}

/// Who may join, in Discord's words.
pub fn join_rule_label(rule: &str) -> &'static str {
    match rule {
        "public" => "Anyone with a link or address can join.",
        "invite" => {
            "Only invited people can join. A link shows a preview, but they need an invite."
        }
        "knock" => "People with a link can ask to join; a moderator lets them in.",
        "restricted" | "knock_restricted" => {
            "Members of the spaces this one allows can join; others need an invite."
        }
        "private" => "Only invited people can join.",
        _ => "Who may join isn't known yet.",
    }
}

fn rule_name(rule: &str) -> &str {
    match rule {
        "public" => "anyone",
        "invite" => "invited people only",
        "knock" => "ask to join",
        "restricted" => "members of allowed spaces",
        "knock_restricted" => "members of allowed spaces, or ask to join",
        other => other,
    }
}

/// When, as the timeline says it.
pub fn when(ts: i64) -> String {
    let Some(t) = chrono::DateTime::from_timestamp_millis(ts) else {
        return String::new();
    };
    let t = t.with_timezone(&chrono::Local);
    let today = chrono::Local::now().date_naive();
    let clock = t.format("%H:%M");
    if t.date_naive() == today {
        format!("Today at {clock}")
    } else if today.pred_opt() == Some(t.date_naive()) {
        format!("Yesterday at {clock}")
    } else {
        format!("{} {clock}", t.format("%-d %b %Y"))
    }
}

fn excerpt(s: &str, n: usize) -> String {
    let mut chars = s.trim().chars();
    let mut out: String = chars.by_ref().take(n).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

impl App {
    fn audit_page(&self) -> Option<(&str, &Draft)> {
        let page = self.server_settings.page.as_ref()?;
        Some((page.space.as_str(), &page.audit))
    }

    fn audit_mut(&mut self) -> Option<&mut Draft> {
        self.server_settings.page.as_mut().map(|p| &mut p.audit)
    }

    fn audit_pending(&self, wanted: impl Fn(&Op) -> bool) -> bool {
        self.pending.values().any(
            |r| matches!(r, Request::ServerSettings(SettingsOp::Audit { op, .. }) if wanted(op)),
        )
    }

    pub fn audit_log_loading(&self) -> bool {
        self.audit_pending(|op| matches!(op, Op::Log(_)))
    }

    /// An unban, revoked invite or address change in flight: they go one
    /// at a time, each after the last one's answer reloads the lists.
    pub fn audit_writing(&self) -> bool {
        self.audit_pending(|op| matches!(op, Op::Write(_)))
    }

    /// May unban `user` in `room`: the ban and kick levels, and a level
    /// above theirs.
    pub fn may_unban(&self, room: &str, user: &str) -> bool {
        self.connected
            && self.live.list.get(room).is_some_and(|r| {
                r.posting
                    .can_moderate(&self.matrix_id, user, Moderation::Unban)
            })
    }

    /// May revoke `user`'s invite to `room`: a kick, by the same rules.
    pub fn may_uninvite(&self, room: &str, user: &str) -> bool {
        self.connected
            && self.live.list.get(room).is_some_and(|r| {
                r.posting
                    .can_moderate(&self.matrix_id, user, Moderation::Kick)
            })
    }

    /// May add, remove or choose the space's addresses.
    pub fn may_address(&self, space: &str) -> bool {
        self.may_set(space, CANONICAL)
    }

    /// May use `perm` (kick or ban) on an ordinary member somewhere in the
    /// server: whether the Bans and Invites tabs have anything to offer.
    fn may_anywhere(&self, space: &str, perms: &[Perm]) -> bool {
        self.connected
            && self.live.server(space).into_iter().any(|room| {
                let mine = self.my_level(room);
                let everyone = self.everyone_in(room);
                perms.iter().all(|p| {
                    mine.zip(self.perm_level(room, *p))
                        .is_some_and(|(me, needed)| me >= needed && me > everyone)
                })
            })
    }

    pub fn bans_read_only(&self, space: &str) -> bool {
        !self.may_anywhere(space, &[Perm::Ban, Perm::Kick])
    }

    pub fn invites_read_only(&self, space: &str) -> bool {
        !self.may_address(space) && !self.may_anywhere(space, &[Perm::Kick])
    }

    /// Someone's name as the server knows them.
    pub fn audit_name(&self, room: &str, user: &str, hint: &str) -> String {
        let snapshot = self
            .server_settings
            .page
            .as_ref()
            .and_then(|p| p.snapshot.as_ref())
            .and_then(|s| s.members.iter().find(|m| m.id == user))
            .map(|m| m.name.as_str())
            .filter(|n| !n.is_empty());
        let space = self.server_settings.page.as_ref().map(|p| p.space.as_str());
        let member = [Some(room), space]
            .into_iter()
            .flatten()
            .filter_map(|r| self.live.list.get(r)?.members.get(user))
            .map(String::as_str)
            .find(|n| !n.is_empty());
        // Someone who left has no member name: the log's events may.
        let logged = || {
            let page = self.server_settings.page.as_ref()?;
            page.audit.log.entries.iter().find_map(|e| match &e.action {
                Action::Member { user: u, name, .. } if u == user && !name.is_empty() => {
                    Some(name.as_str())
                }
                _ => None,
            })
        };
        snapshot
            .or(member)
            .or(Some(hint).filter(|h| !h.is_empty()))
            .or_else(logged)
            .unwrap_or_else(|| crate::rooms::short(user))
            .to_owned()
    }

    /// A room of the server as the log names it: the server, a category or
    /// a channel.
    pub fn audit_place(&self, room: &str) -> String {
        let space = self.server_settings.page.as_ref().map(|p| p.space.as_str());
        match self.live.list.get(room) {
            _ if space == Some(room) => "the server".into(),
            Some(r) if r.space => format!("the category {}", r.name),
            Some(r) => format!("#{}", r.name),
            None => room.to_owned(),
        }
    }

    /// A level as the Roles tab names it: Owner, Admin, Moderator, a custom
    /// role, Member, or its number.
    fn level_text(&self, level: i64, everyone: i64) -> String {
        let space = self.server_settings.page.as_ref().map(|p| p.space.as_str());
        level_name(level, everyone, space.and_then(|s| self.titles(s)))
    }

    /// An entry as words, with its details.
    pub fn audit_line(&self, e: &Entry) -> Line {
        let actor = self.audit_name(&e.room, &e.sender, "");
        let place = self.audit_place(&e.room);
        let server = self
            .server_settings
            .page
            .as_ref()
            .is_some_and(|p| p.space == e.room);
        let line = Line::default().name(actor);
        match &e.action {
            Action::Created => line.say(format!(" created {place}")),
            Action::Member {
                change,
                user,
                name,
                reason,
            } => {
                let target = self.audit_name(&e.room, user, name);
                let line = match change {
                    Membership::Kick => line
                        .say(" kicked ")
                        .name(target)
                        .say(format!(" from {place}")),
                    Membership::Ban => line
                        .say(" banned ")
                        .name(target)
                        .say(format!(" from {place}")),
                    Membership::Unban => line
                        .say(" unbanned ")
                        .name(target)
                        .say(format!(" in {place}")),
                    Membership::Invite => line
                        .say(" invited ")
                        .name(target)
                        .say(format!(" to {place}")),
                    Membership::Uninvite => line
                        .say(" revoked ")
                        .name(target)
                        .say(format!("'s invite to {place}")),
                };
                if reason.is_empty() {
                    line
                } else {
                    line.detail(format!("Reason: {reason}"))
                }
            }
            Action::Power(None) => line.say(format!(" set the roles and permissions of {place}")),
            Action::Power(Some(d)) => {
                let changes =
                    d.users.len() + d.perms.len() + usize::from(d.defaults.0 != d.defaults.1);
                let mut line = match d.users.as_slice() {
                    [(user, before, after)] if changes == 1 => {
                        return line
                            .say(" changed ")
                            .name(self.audit_name(&e.room, user, ""))
                            .say(format!(
                                "'s role in {place} from {} to {}",
                                self.level_text(*before, d.defaults.0),
                                self.level_text(*after, d.defaults.1)
                            ));
                    }
                    _ if d.perms.is_empty() && d.defaults.0 == d.defaults.1 && !d.other => {
                        line.say(format!(" changed roles in {place}"))
                    }
                    _ => line.say(format!(" updated the permissions of {place}")),
                };
                for (user, before, after) in &d.users {
                    line = line.detail(format!(
                        "{}: {} → {}",
                        self.audit_name(&e.room, user, ""),
                        self.level_text(*before, d.defaults.0),
                        self.level_text(*after, d.defaults.1)
                    ));
                }
                if d.defaults.0 != d.defaults.1 {
                    line = line.detail(format!(
                        "Everyone's power level: {} → {}",
                        d.defaults.0, d.defaults.1
                    ));
                }
                for (perm, before, after) in &d.perms {
                    let name = |l: &Option<i64>| {
                        l.map_or_else(|| "unknown".into(), |l| self.level_text(l, d.defaults.1))
                    };
                    line = line.detail(format!(
                        "{}: {} → {}",
                        perm.label(),
                        name(before),
                        name(after)
                    ));
                }
                if d.other {
                    line = line.detail("Other power levels changed.");
                }
                line
            }
            Action::Name { from, to } => {
                let what = if server { "the server" } else { "a channel" };
                match (from.is_empty(), to.is_empty()) {
                    (_, true) => line.say(format!(" removed the name of {what}")),
                    (true, false) => line.say(format!(" named {what} ")).name(to.clone()),
                    (false, false) => line
                        .say(format!(" renamed {what} from "))
                        .name(from.clone())
                        .say(" to ")
                        .name(to.clone()),
                }
            }
            Action::Topic { to } if to.trim().is_empty() => {
                line.say(format!(" removed the topic of {place}"))
            }
            Action::Topic { to } => line
                .say(format!(" changed the topic of {place}"))
                .detail(excerpt(to, 200)),
            Action::Picture { banner, removed } => {
                let what = match (banner, server) {
                    (true, _) => "the server banner".to_owned(),
                    (false, true) => "the server icon".to_owned(),
                    (false, false) => format!("the picture of {place}"),
                };
                line.say(format!(
                    " {} {what}",
                    if *removed { "removed" } else { "changed" }
                ))
            }
            Action::Channel { child, added } => {
                let name = self.audit_place(child);
                let name = if name == *child {
                    format!("a room ({child})")
                } else {
                    name
                };
                if *added {
                    line.say(" added ").name(name).say(format!(" to {place}"))
                } else {
                    line.say(" removed ")
                        .name(name)
                        .say(format!(" from {place}"))
                }
            }
            Action::Addresses {
                added,
                removed,
                main,
                main_changed,
            } => {
                let mut line = match (added.as_slice(), removed.as_slice()) {
                    ([one], []) => line.say(" added the address ").name(one.clone()),
                    ([], [one]) => line.say(" removed the address ").name(one.clone()),
                    _ if *main_changed && added.is_empty() && removed.is_empty() => match main {
                        Some(main) => line
                            .say(" made ")
                            .name(main.clone())
                            .say(" the main address"),
                        None => line.say(" removed the main address"),
                    },
                    _ => line.say(format!(" changed the addresses of {place}")),
                };
                if added.len() + removed.len() > 1 {
                    for a in added {
                        line = line.detail(format!("Added {a}"));
                    }
                    for a in removed {
                        line = line.detail(format!("Removed {a}"));
                    }
                }
                if *main_changed && (added.len() + removed.len()) > 0 {
                    line = line.detail(match main {
                        Some(main) => format!("Main address: {main}"),
                        None => "No main address".into(),
                    });
                }
                line
            }
            Action::JoinRule { rule } => line.say(format!(
                " changed who can join {place}: {}",
                rule_name(rule)
            )),
        }
    }

    /// The log as the filters show it.
    pub fn audit_entries(&self) -> Vec<&Entry> {
        let Some((_, draft)) = self.audit_page() else {
            return Vec::new();
        };
        draft
            .log
            .shown()
            .into_iter()
            .filter(|e| draft.actor.as_ref().is_none_or(|a| *a == e.sender))
            .filter(|e| draft.filter.matches(&e.action))
            .collect()
    }

    /// The user filter's choices: everyone, then each moderator in the
    /// loaded log, by name.
    pub fn audit_actors(&self) -> Vec<Who> {
        let Some((space, draft)) = self.audit_page() else {
            return Vec::new();
        };
        let ids: BTreeSet<&str> = draft
            .log
            .entries
            .iter()
            .map(|e| e.sender.as_str())
            .collect();
        let mut out: Vec<Who> = ids
            .into_iter()
            .map(|id| Who {
                id: Some(id.to_owned()),
                label: self.audit_name(space, id, ""),
            })
            .collect();
        out.sort_by_cached_key(|w| (w.label.to_lowercase(), w.id.clone()));
        out.insert(
            0,
            Who {
                id: None,
                label: "All Users".into(),
            },
        );
        out
    }

    /// Bans or invites, a row per person: the space's first, then the
    /// newest.
    pub fn audit_people(&self, banned: bool) -> Vec<Person<'_>> {
        let Some((space, draft)) = self.audit_page() else {
            return Vec::new();
        };
        let Some(roster) = &draft.roster else {
            return Vec::new();
        };
        let mut by: BTreeMap<&str, Vec<&Listed>> = BTreeMap::new();
        for l in roster.members.iter().filter(|l| l.banned == banned) {
            by.entry(&l.user).or_default().push(l);
        }
        let mut out: Vec<Person> = by
            .into_iter()
            .map(|(user, mut rooms)| {
                rooms.sort_by_key(|l| (l.room != space, std::cmp::Reverse(l.ts)));
                let name = rooms
                    .iter()
                    .map(|l| l.name.as_str())
                    .find(|n| !n.is_empty())
                    .unwrap_or_default();
                Person { user, name, rooms }
            })
            .collect();
        out.sort_by_key(|p| std::cmp::Reverse(p.rooms.iter().map(|l| l.ts).max()));
        out
    }

    /// The rooms of `person`'s where this account may unban them or revoke
    /// their invite.
    pub fn audit_rooms(&self, person: &Person, banned: bool) -> Vec<String> {
        person
            .rooms
            .iter()
            .filter(|l| {
                if banned {
                    self.may_unban(&l.room, person.user)
                } else {
                    self.may_uninvite(&l.room, person.user)
                }
            })
            .map(|l| l.room.clone())
            .collect()
    }

    /// This account's homeserver, where new addresses go.
    pub fn address_server(&self) -> &str {
        self.matrix_id
            .split_once(':')
            .map_or("", |(_, server)| server)
    }

    /// The space's link: its main address's, or one by room ID.
    pub fn space_link(&self, space: &str, addresses: Option<&Addresses>) -> String {
        match addresses.and_then(|a| a.main.as_deref().or(a.alt.first().map(String::as_str))) {
            Some(alias) => address_link(alias),
            None => crate::context_menu::matrix_to(space, None, &self.matrix_id),
        }
    }

    /// A tab was chosen: Audit Log reads the log again, Bans and Invites
    /// the lists.
    pub fn audit_opened(&mut self, space: String, tab: Tab) {
        match tab {
            Tab::AuditLog => self.load_log(space, true),
            Tab::Bans | Tab::Invites => self.load_roster(space),
            _ => {}
        }
    }

    fn audit_command(&mut self, space: String, request: wire::Request, op: Op) {
        let request = engine::Request::Audit(request);
        self.command(
            move |id| Command::SpaceSettings { id, request },
            Request::ServerSettings(SettingsOp::Audit { space, op }),
        );
    }

    /// Read the log from the present (`fresh`) or one page further back.
    fn load_log(&mut self, space: String, fresh: bool) {
        let rooms: Vec<String> = self
            .live
            .server(&space)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let loading = self.audit_log_loading();
        let Some(draft) = self.audit_mut() else {
            return;
        };
        let log = &mut draft.log;
        if fresh {
            log.generation += 1;
            log.entries.clear();
            log.auto = 0;
            log.rooms = rooms.into_iter().map(|r| (r, Cursor::default())).collect();
        } else if loading {
            return;
        }
        let pages: Vec<(String, Option<String>)> = log
            .rooms
            .iter()
            .filter(|(_, c)| !c.done)
            .map(|(r, c)| (r.clone(), c.next.clone()))
            .collect();
        if pages.is_empty() {
            return;
        }
        let generation = log.generation;
        self.audit_command(
            space,
            wire::Request::Log { rooms: pages },
            Op::Log(generation),
        );
    }

    fn load_roster(&mut self, space: String) {
        let rooms: Vec<String> = self
            .live
            .server(&space)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let Some(draft) = self.audit_mut() else {
            return;
        };
        draft.roster_asked += 1;
        let asked = draft.roster_asked;
        self.audit_command(
            space.clone(),
            wire::Request::Roster { space, rooms },
            Op::Roster(asked),
        );
    }

    fn audit_note(&mut self, text: impl Into<String>, problem: bool) {
        if let Some(page) = &mut self.server_settings.page {
            page.note = Some(Note {
                text: text.into(),
                problem,
            });
        }
    }

    /// The tabs' input (server_settings.rs routes it here).
    pub fn audit_input(&mut self, space: String, input: Input) -> Task<Msg> {
        let writing = self.audit_writing();
        match input {
            Input::More => {
                if let Some(d) = self.audit_mut() {
                    d.log.auto = 0;
                }
                self.load_log(space, false);
            }
            Input::Actor(actor) => {
                if let Some(d) = self.audit_mut() {
                    d.actor = actor;
                }
            }
            Input::Filter(filter) => {
                if let Some(d) = self.audit_mut() {
                    d.filter = filter;
                }
            }
            Input::Address(v) => {
                if let Some(d) = self.audit_mut() {
                    d.address = v
                        .trim()
                        .trim_start_matches('#')
                        .split(':')
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .take(ADDRESS_LIMIT)
                        .collect();
                }
            }
            Input::Copy(link) => {
                self.audit_note("Link copied.", false);
                return crate::context_menu::copy(link);
            }
            _ if writing => {}
            Input::Unban(user) => self.lift(space, user, true),
            Input::Uninvite(user) => self.lift(space, user, false),
            Input::AddAddress if self.may_address(&space) => {
                let local = self
                    .audit_page()
                    .map(|(_, d)| d.address.clone())
                    .unwrap_or_default();
                if !valid_local(&local) {
                    self.audit_note(
                        "An address is 1 to 64 letters, numbers, dots, dashes or underscores.",
                        true,
                    );
                    return iced::widget::operation::focus(ADDRESS_FIELD);
                }
                let alias = format!("#{local}:{}", self.address_server());
                let taken = self
                    .audit_page()
                    .and_then(|(_, d)| d.roster.as_ref())
                    .is_some_and(|r| r.addresses.all().contains(&alias.as_str()));
                if taken {
                    self.audit_note(format!("{alias} is already this server's."), true);
                    return Task::none();
                }
                self.address_edit(space, AddressEdit::Add(alias));
            }
            Input::RemoveAddress(alias) if self.may_address(&space) => {
                self.address_edit(space, AddressEdit::Remove(alias));
            }
            Input::MainAddress(alias) if self.may_address(&space) => {
                self.address_edit(space, AddressEdit::Main(alias));
            }
            _ => {}
        }
        Task::none()
    }

    /// Unban someone (`banned`) or revoke their invite, in each room this
    /// account may.
    fn lift(&mut self, space: String, user: String, banned: bool) {
        let Some(person) = self
            .audit_people(banned)
            .into_iter()
            .find(|p| p.user == user)
        else {
            return;
        };
        let rooms = self.audit_rooms(&person, banned);
        let name = self.audit_name(&space, &user, person.name);
        if rooms.is_empty() {
            return;
        }
        let (request, write) = if banned {
            (
                wire::Request::Unban {
                    rooms,
                    user: user.clone(),
                    reason: String::new(),
                },
                Write::Unban { user, name },
            )
        } else {
            (
                wire::Request::Uninvite {
                    rooms,
                    user: user.clone(),
                    reason: String::new(),
                },
                Write::Uninvite { user, name },
            )
        };
        if let Some(page) = &mut self.server_settings.page {
            page.note = None;
        }
        self.audit_command(space, request, Op::Write(write));
    }

    fn address_edit(&mut self, space: String, edit: AddressEdit) {
        if let Some(page) = &mut self.server_settings.page {
            page.note = None;
        }
        self.audit_command(
            space.clone(),
            wire::Request::Address {
                space,
                edit: edit.clone(),
            },
            Op::Write(Write::Address(edit)),
        );
    }

    /// The engine's answer to one of these tabs' requests.
    pub fn audit_answer(&mut self, space: String, op: Op, result: Result<Reply, Failure>) {
        let server = self.address_server().to_owned();
        let Some(page) = self
            .server_settings
            .page
            .as_mut()
            .filter(|p| p.space == space)
        else {
            return;
        };
        let draft = &mut page.audit;
        match op {
            Op::Log(generation) => {
                if generation != draft.log.generation {
                    return;
                }
                let log = &mut draft.log;
                let Ok(Reply::Audit(wire::Reply::Log(pages))) = result else {
                    // Nothing came back: every room asked stays where it
                    // was, and Load Older asks again.
                    page.note = Some(Note {
                        text: "Couldn't read the server's history. Check your connection.".into(),
                        problem: true,
                    });
                    return;
                };
                for (room, page) in pages {
                    let Some(cursor) = log.rooms.get_mut(&room) else {
                        continue;
                    };
                    match page {
                        Ok(page) => {
                            cursor.done = page.next.is_none();
                            cursor.next = page.next;
                            if let Some(oldest) = page.oldest {
                                cursor.oldest =
                                    Some(cursor.oldest.map_or(oldest, |o| o.min(oldest)));
                            }
                            log.add(page.entries);
                        }
                        Err(_) => {
                            cursor.done = true;
                            cursor.failed = true;
                        }
                    }
                }
                // Too little shows yet: read on, a few pages at most.
                let short = log.shown().len() < WANTED;
                if short && log.more() && log.auto < AUTO_LOADS {
                    log.auto += 1;
                    self.load_log(space, false);
                }
            }
            Op::Roster(asked) => {
                if asked != draft.roster_asked {
                    return;
                }
                match result {
                    Ok(Reply::Audit(wire::Reply::Roster(roster))) => {
                        draft.roster = Some(roster);
                        draft.roster_failed = false;
                    }
                    _ => draft.roster_failed = draft.roster.is_none(),
                }
            }
            Op::Write(write) => {
                let note = match (&write, &result) {
                    (
                        Write::Unban { name, .. } | Write::Uninvite { name, .. },
                        Ok(Reply::Audit(wire::Reply::Members(rooms))),
                    ) => {
                        let failed = rooms.iter().filter(|(_, r)| r.is_err()).count();
                        let done = rooms.len() - failed;
                        let verb = if matches!(write, Write::Unban { .. }) {
                            "Unbanned"
                        } else {
                            "Revoked the invite of"
                        };
                        match (done, failed) {
                            (_, 0) => Note {
                                text: format!("{verb} {name}."),
                                problem: false,
                            },
                            (0, _) => Note {
                                text: format!(
                                    "Couldn't do that for {name}. Check your role and connection."
                                ),
                                problem: true,
                            },
                            _ => Note {
                                text: format!(
                                    "{verb} {name} in {done} of {} rooms; the rest refused.",
                                    rooms.len()
                                ),
                                problem: true,
                            },
                        }
                    }
                    (Write::Address(edit), Ok(Reply::Audit(wire::Reply::Addresses(addresses)))) => {
                        if let Some(roster) = &mut draft.roster {
                            roster.addresses = addresses.clone();
                        }
                        let alias = edit.alias();
                        let ours = alias.rsplit_once(':').is_some_and(|(_, s)| s == server);
                        Note {
                            text: match edit {
                                AddressEdit::Add(_) => format!("Added {alias}."),
                                AddressEdit::Main(_) => format!("{alias} is the main address now."),
                                AddressEdit::Remove(_) if ours => {
                                    format!(
                                        "Removed {alias}. Its link no longer finds this server."
                                    )
                                }
                                AddressEdit::Remove(_) => format!(
                                    "{alias} is no longer listed. Its own homeserver still \
                                     points it here: only someone there can delete it."
                                ),
                            },
                            problem: false,
                        }
                    }
                    (Write::Address(AddressEdit::Add(alias)), _) => Note {
                        text: format!(
                            "Couldn't add {alias}. It may be taken, or your role can't publish addresses."
                        ),
                        problem: true,
                    },
                    (Write::Address(edit), _) => Note {
                        text: format!(
                            "Couldn't change {}. Check your role and connection.",
                            edit.alias()
                        ),
                        problem: true,
                    },
                    (_, _) => Note {
                        text: "Couldn't do that. Check your role and connection.".into(),
                        problem: true,
                    },
                };
                let added = matches!(write, Write::Address(AddressEdit::Add(_))) && !note.problem;
                if added {
                    draft.address.clear();
                }
                page.note = Some(note);
                // What the homeserver has now, after success or failure.
                self.load_roster(space);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::{
            RoomList, RoomSummary,
            space_settings::audit::{Page, PowerDiff},
        },
        server_settings::Input as Settings,
    };
    use serde_json::json;

    fn app(level: i64) -> (App, async_channel::Receiver<Command>) {
        let (backend, _) = async_channel::bounded(8);
        let (sdk, rx) = async_channel::bounded(16);
        let mut app = App::new(backend);
        app.sdk = Some(sdk);
        app.logged_in = true;
        app.connected = true;
        app.verified = true;
        app.matrix_id = "@me:h".into();
        let power = json!({"users": {"@me:h": level, "@boss:h": 100}, "users_default": 0,
            "state_default": 50, "kick": 50, "ban": 50, "events": {}});
        let doc = |content: serde_json::Value| crate::permissions::StateDoc {
            event_id: "$p".into(),
            sender: "@owner:h".into(),
            content,
            redacted: false,
        };
        let create = doc(json!({"room_version": "10"}));
        let rooms = ["!space:h", "!general:h"].map(|id| RoomSummary {
            id: id.into(),
            name: id[1..id.find(':').unwrap()].into(),
            space: id == "!space:h",
            create: Some(create.clone()),
            power: Some(doc(power.clone())),
            ..Default::default()
        });
        app.live.apply_engine(RoomList {
            rooms: rooms.into(),
            ..Default::default()
        });
        app.live
            .children
            .insert("!space:h".into(), ["!general:h".to_owned()].into());
        let _ = app.server_settings(Settings::Open("!space:h".into()));
        // The settings load.
        let _ = rx.try_recv();
        (app, rx)
    }

    fn sent(rx: &async_channel::Receiver<Command>) -> (i64, wire::Request) {
        match rx.try_recv() {
            Ok(Command::SpaceSettings {
                id,
                request: engine::Request::Audit(request),
            }) => (id, request),
            _ => panic!("no audit request"),
        }
    }

    fn entry(room: &str, event: &str, ts: i64, sender: &str, action: Action) -> Entry {
        Entry {
            initial: false,
            room: room.into(),
            event: event.into(),
            sender: sender.into(),
            ts,
            action,
        }
    }

    fn ban(user: &str, reason: &str) -> Action {
        Action::Member {
            change: Membership::Ban,
            user: user.into(),
            name: String::new(),
            reason: reason.into(),
        }
    }

    #[test]
    fn the_log_merges_rooms_only_as_far_back_as_each_has_been_read() {
        let (mut app, rx) = app(100);
        let _ = app.server_settings(Settings::Tab(Tab::AuditLog));
        let (id, request) = sent(&rx);
        let wire::Request::Log { rooms } = request else {
            panic!("not a log request");
        };
        assert_eq!(
            rooms,
            [
                ("!general:h".to_owned(), None),
                ("!space:h".to_owned(), None)
            ]
        );
        let pages = vec![
            (
                "!space:h".to_owned(),
                Ok(Page {
                    entries: vec![
                        entry("!space:h", "$b", 500, "@boss:h", ban("@x:h", "spam")),
                        entry("!space:h", "$old", 100, "@boss:h", ban("@y:h", "")),
                    ],
                    next: Some("t1".into()),
                    oldest: Some(100),
                }),
            ),
            (
                "!general:h".to_owned(),
                Ok(Page {
                    entries: vec![entry("!general:h", "$k", 300, "@me:h", ban("@z:h", ""))],
                    next: Some("t2".into()),
                    oldest: Some(250),
                }),
            ),
        ];
        app.space_settings_answer(id, Ok(Reply::Audit(wire::Reply::Log(pages))));
        // #general is read back to 250 only: the space's entry at 100 waits.
        let shown: Vec<&str> = app
            .audit_entries()
            .iter()
            .map(|e| e.event.as_str())
            .collect();
        assert_eq!(shown, ["$b", "$k"]);
        // Too few showed: the next pages were asked for without a click.
        let (id, request) = sent(&rx);
        let wire::Request::Log { rooms } = request else {
            panic!("not a log request");
        };
        assert_eq!(
            rooms,
            [
                ("!general:h".to_owned(), Some("t2".into())),
                ("!space:h".to_owned(), Some("t1".into()))
            ]
        );
        let ends = vec![
            ("!space:h".to_owned(), Ok(Page::default())),
            ("!general:h".to_owned(), Ok(Page::default())),
        ];
        app.space_settings_answer(id, Ok(Reply::Audit(wire::Reply::Log(ends))));
        let shown: Vec<&str> = app
            .audit_entries()
            .iter()
            .map(|e| e.event.as_str())
            .collect();
        assert_eq!(shown, ["$b", "$k", "$old"]);
        assert!(!app.server_settings.page.as_ref().unwrap().audit.log.more());

        // The filters: by who did it, and by action.
        let _ = app.server_settings(Settings::Audit(Input::Actor(Some("@me:h".into()))));
        assert_eq!(app.audit_entries().len(), 1);
        let _ = app.server_settings(Settings::Audit(Input::Actor(None)));
        let _ = app.server_settings(Settings::Audit(Input::Filter(Filter::Kick)));
        assert!(app.audit_entries().is_empty());
        let actors: Vec<_> = app.audit_actors().into_iter().map(|w| w.id).collect();
        assert_eq!(actors, [None, Some("@boss:h".into()), Some("@me:h".into())]);
    }

    #[test]
    fn entries_read_as_discord_says_them() {
        let (app, _) = app(100);
        let line = app.audit_line(&entry(
            "!general:h",
            "$e",
            1,
            "@boss:h",
            ban("@x:h", "spam"),
        ));
        assert_eq!(line.text(), "boss banned x from #general");
        assert_eq!(line.details, ["Reason: spam"]);
        let roles = entry(
            "!space:h",
            "$p",
            1,
            "@boss:h",
            Action::Power(Some(PowerDiff {
                users: vec![("@x:h".into(), 0, 50)],
                defaults: (0, 0),
                ..Default::default()
            })),
        );
        assert_eq!(
            app.audit_line(&roles).text(),
            "boss changed x's role in the server from Member to Moderator"
        );
        let perms = entry(
            "!general:h",
            "$q",
            1,
            "@boss:h",
            Action::Power(Some(PowerDiff {
                perms: vec![(Perm::Kick, Some(50), Some(100))],
                ..Default::default()
            })),
        );
        let line = app.audit_line(&perms);
        assert_eq!(line.text(), "boss updated the permissions of #general");
        assert_eq!(line.details, ["Kick members: Moderator → Admin"]);
    }

    #[test]
    fn settings_made_while_creating_a_room_fold_into_created() {
        let mut log = Log::default();
        log.rooms.insert(
            "!r:h".into(),
            Cursor {
                done: true,
                ..Default::default()
            },
        );
        let first = |e: Entry| Entry { initial: true, ..e };
        log.add(vec![
            first(entry("!r:h", "$c", 1_000, "@a:h", Action::Created)),
            first(entry(
                "!r:h",
                "$n",
                1_500,
                "@a:h",
                Action::Name {
                    from: String::new(),
                    to: "general".into(),
                },
            )),
            first(entry("!r:h", "$p", 2_000, "@a:h", Action::Power(None))),
            // A change, however soon, and a first setting much later.
            entry(
                "!r:h",
                "$role",
                3_000,
                "@a:h",
                Action::Power(Some(PowerDiff::default())),
            ),
            first(entry(
                "!r:h",
                "$later",
                60_000,
                "@a:h",
                Action::Topic { to: "t".into() },
            )),
            entry("!r:h", "$i", 1_200, "@a:h", ban("@x:h", "")),
        ]);
        let shown: Vec<&str> = log.shown().iter().map(|e| e.event.as_str()).collect();
        assert_eq!(shown, ["$later", "$role", "$i", "$c"]);
    }

    fn listed(room: &str, user: &str, banned: bool) -> Listed {
        Listed {
            room: room.into(),
            user: user.into(),
            name: String::new(),
            banned,
            sender: "@boss:h".into(),
            reason: "spam".into(),
            ts: 5,
        }
    }

    fn roster(app: &mut App, rx: &async_channel::Receiver<Command>) {
        let _ = app.server_settings(Settings::Tab(Tab::Bans));
        let (id, request) = sent(rx);
        assert!(matches!(request, wire::Request::Roster { .. }));
        let roster = Roster {
            members: vec![
                listed("!general:h", "@x:h", true),
                listed("!space:h", "@x:h", true),
                listed("!general:h", "@boss:h", true),
                listed("!space:h", "@new:h", false),
            ],
            addresses: Addresses {
                main: Some("#club:h".into()),
                ..Default::default()
            },
            failed: Vec::new(),
        };
        app.space_settings_answer(id, Ok(Reply::Audit(wire::Reply::Roster(roster))));
    }

    #[test]
    fn unbanning_covers_each_room_this_account_may_unban_in() {
        let (mut app, rx) = app(50);
        roster(&mut app, &rx);
        let banned = app.audit_people(true);
        let users: Vec<&str> = banned.iter().map(|p| p.user).collect();
        assert_eq!(users.len(), 2);
        let x = banned.iter().find(|p| p.user == "@x:h").unwrap();
        assert_eq!(x.first().room, "!space:h");
        assert_eq!(app.audit_rooms(x, true), ["!space:h", "!general:h"]);
        // Someone above this account can't be unbanned by it.
        let boss = banned.iter().find(|p| p.user == "@boss:h").unwrap();
        assert!(app.audit_rooms(boss, true).is_empty());
        let _ = app.server_settings(Settings::Audit(Input::Unban("@boss:h".into())));
        assert!(rx.try_recv().is_err());
        let _ = app.server_settings(Settings::Audit(Input::Unban("@x:h".into())));
        let (id, request) = sent(&rx);
        assert_eq!(
            request,
            wire::Request::Unban {
                rooms: vec!["!space:h".into(), "!general:h".into()],
                user: "@x:h".into(),
                reason: String::new()
            }
        );
        // One at a time.
        let _ = app.server_settings(Settings::Audit(Input::Uninvite("@new:h".into())));
        assert!(rx.try_recv().is_err());
        let answer = vec![
            ("!space:h".to_owned(), Ok(())),
            ("!general:h".to_owned(), Err(Failure::Failed)),
        ];
        app.space_settings_answer(id, Ok(Reply::Audit(wire::Reply::Members(answer))));
        let note = app
            .server_settings
            .page
            .as_ref()
            .unwrap()
            .note
            .clone()
            .unwrap();
        assert!(note.problem && note.text.contains("1 of 2"), "{note:?}");
        // The lists are read again.
        assert!(matches!(sent(&rx).1, wire::Request::Roster { .. }));
    }

    #[test]
    fn a_member_without_permission_changes_nothing() {
        let (mut app, rx) = app(0);
        roster(&mut app, &rx);
        assert!(app.bans_read_only("!space:h"));
        assert!(app.invites_read_only("!space:h"));
        let _ = app.server_settings(Settings::Audit(Input::Unban("@x:h".into())));
        let _ = app.server_settings(Settings::Audit(Input::Uninvite("@new:h".into())));
        let _ = app.server_settings(Settings::Audit(Input::Address("mine".into())));
        let _ = app.server_settings(Settings::Audit(Input::AddAddress));
        let _ = app.server_settings(Settings::Audit(Input::RemoveAddress("#club:h".into())));
        assert!(rx.try_recv().is_err());
        // Reading is everyone's: the log loads for them too.
        let _ = app.server_settings(Settings::Tab(Tab::AuditLog));
        assert!(matches!(sent(&rx).1, wire::Request::Log { .. }));
    }

    #[test]
    fn addresses_go_to_this_homeserver_and_are_checked_first() {
        let (mut app, rx) = app(100);
        roster(&mut app, &rx);
        assert!(!app.invites_read_only("!space:h"));
        let _ = app.server_settings(Settings::Audit(Input::Address("#bad name".into())));
        let _ = app.server_settings(Settings::Audit(Input::AddAddress));
        assert!(rx.try_recv().is_err());
        let _ = app.server_settings(Settings::Audit(Input::Address("club".into())));
        let _ = app.server_settings(Settings::Audit(Input::AddAddress));
        assert!(rx.try_recv().is_err(), "#club:h is taken");
        let _ = app.server_settings(Settings::Audit(Input::Address("#makers:other".into())));
        let _ = app.server_settings(Settings::Audit(Input::AddAddress));
        let (id, request) = sent(&rx);
        assert_eq!(
            request,
            wire::Request::Address {
                space: "!space:h".into(),
                edit: AddressEdit::Add("#makers:h".into())
            }
        );
        let fresh = Addresses {
            main: Some("#club:h".into()),
            alt: vec!["#makers:h".into()],
            ..Default::default()
        };
        app.space_settings_answer(id, Ok(Reply::Audit(wire::Reply::Addresses(fresh.clone()))));
        let draft = &app.server_settings.page.as_ref().unwrap().audit;
        assert_eq!(draft.roster.as_ref().unwrap().addresses, fresh);
        assert!(draft.address.is_empty());
        assert_eq!(
            app.space_link("!space:h", Some(&fresh)),
            "https://matrix.to/#/#club:h"
        );
        assert!(valid_local("my-club_2.0") && !valid_local("") && !valid_local("a b"));
    }
}
